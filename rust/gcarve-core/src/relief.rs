// "And he carved all the walls of the house round about with carved figures of cherubims and palm trees and open flowers, within and without." 1 Kings 6:29 (KJV)
//! 3D reliefs (C++ `core/relief.*`): a height-field carved into the board (top at the surface, base `depth` below),
//! loaded from STL, placed at x,y with size w,h. 3D toolpaths (raster finishing, layered roughing) are generated from
//! the field with the tool's shape (ball, flat or V) so the cutter never gouges the model.

use crate::cam::{clampf, cut_to, rapid_to, CamResult, Material, Op, Tool, ToolType};
use crate::geom::{dist, flatten, pt, Contour, Pt, Rect};
use crate::job::{Move, Toolpath};
use std::f64::consts::PI;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Pt3 {
    pub x: f64,
    pub y: f64,
    pub z: f64,
}
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Triangle {
    pub a: Pt3,
    pub b: Pt3,
    pub c: Pt3,
}

/// STL (binary or ASCII), 3MF (a zip) or OBJ from the file's bytes (the engine does no file I/O: the caller reads the
/// file).
pub fn load_stl(data: &[u8]) -> Result<Vec<Triangle>, String> {
    if data.starts_with(b"PK\x03\x04") {
        return crate::threemf::load_3mf(data);
    }
    if is_obj(data) {
        return load_obj(data);
    }
    let mut out = Vec::new();
    // binary: 80-byte header + uint32 count + 50 bytes per triangle; ASCII starts with "solid" and has "facet" words
    let ascii = data.starts_with(b"solid") && data.windows(5).any(|w| w == b"facet");
    let binary = |n: usize| -> Vec<Triangle> {
        (0..n)
            .map(|i| {
                let f = |k: usize| {
                    let o = 84 + i * 50 + 12 + k * 4;
                    f32::from_le_bytes(data[o..o + 4].try_into().unwrap()) as f64
                };
                let p = |k: usize| Pt3 { x: f(k), y: f(k + 1), z: f(k + 2) };
                Triangle { a: p(0), b: p(3), c: p(6) }
            })
            .collect()
    };
    // the triangles a binary file can hold: its own count, cut to what is really there (some exporters pad the end
    // or write a wrong count; error log 2026-11-22: "no triangles in the STL file" twice)
    let fits = if data.len() >= 84 {
        let n = u32::from_le_bytes(data[80..84].try_into().unwrap()) as usize;
        n.min((data.len() - 84) / 50)
    } else {
        0
    };
    // checked: on 32-bit (web, Windows 7 x86) a made-up count wrapped the sum and passed, then reserve() panicked
    if !ascii && fits > 0 && fits.checked_mul(50).and_then(|b| b.checked_add(84)) == Some(data.len()) {
        return Ok(binary(fits));
    }
    let text = String::from_utf8_lossy(data);
    let mut tok = text.split_ascii_whitespace();
    let mut verts: Vec<Pt3> = Vec::new();
    'parse: while let Some(t) = tok.next() {
        if t.eq_ignore_ascii_case("vertex") {
            let mut v = [0.0; 3];
            for c in &mut v {
                match tok.next().and_then(|s| s.parse::<f64>().ok()) {
                    Some(x) => *c = x,
                    None => break 'parse, // like a failed `istream >>`: stop reading
                }
            }
            verts.push(Pt3 { x: v[0], y: v[1], z: v[2] });
            if verts.len() == 3 {
                out.push(Triangle { a: verts[0], b: verts[1], c: verts[2] });
                verts.clear();
            }
        }
    }
    if out.is_empty() && fits > 0 {
        out = binary(fits);
    }
    if out.is_empty() {
        return Err("no triangles in the STL file".into());
    }
    Ok(out)
}

/// Wavefront OBJ text: "v" and "f" lines (an ASCII STL starts with "solid"; a binary one has no such lines).
fn is_obj(data: &[u8]) -> bool {
    if data.starts_with(b"solid") {
        return false;
    }
    // a binary STL whose size adds up stays an STL whatever bytes its header or numbers hold
    if data.len() >= 84 && (u32::from_le_bytes(data[80..84].try_into().unwrap()) as usize).checked_mul(50).and_then(|b| b.checked_add(84)) == Some(data.len()) {
        return false;
    }
    let head = String::from_utf8_lossy(&data[..data.len().min(1 << 20)]);
    let has = |k: &str| head.lines().any(|l| l.trim_start().starts_with(k));
    has("v ") && (has("f ") || head.len() == 1 << 20)
}

/// Wavefront OBJ: vertices (`v x y z`) and faces (`f 1 2 3 4`, `f 1/1/1 …`, negative = counted back from the last
/// vertex), polygons split into fans. OBJ is Y-up by convention (Blender, Maya, most exporters): turned Z-up the way
/// Blender reads it back, so the model lies as it did in the modelling program. Materials, normals and groups are
/// ignored.
pub fn load_obj(data: &[u8]) -> Result<Vec<Triangle>, String> {
    let text = String::from_utf8_lossy(data);
    let mut verts: Vec<Pt3> = Vec::new();
    let mut out = Vec::new();
    for line in text.lines() {
        let mut w = line.split_ascii_whitespace();
        match w.next() {
            Some("v") => {
                let c: Vec<f64> = w.take(3).filter_map(|s| s.parse().ok()).collect();
                if c.len() == 3 && c.iter().all(|v| v.is_finite()) {
                    verts.push(Pt3 { x: c[0], y: -c[2], z: c[1] });
                } else {
                    return Err("damaged vertex in the OBJ file".into());
                }
            }
            Some("f") => {
                let ids: Vec<usize> = w
                    .filter_map(|t| t.split('/').next()?.parse::<i64>().ok())
                    .filter_map(|i| if i > 0 { usize::try_from(i - 1).ok() } else { verts.len().checked_sub(i.unsigned_abs() as usize) })
                    .filter(|&i| i < verts.len())
                    .collect();
                for k in 1..ids.len().saturating_sub(1) {
                    out.push(Triangle { a: verts[ids[0]], b: verts[ids[k]], c: verts[ids[k + 1]] });
                }
            }
            _ => {}
        }
    }
    if out.is_empty() {
        return Err("no faces in the OBJ file".into());
    }
    Ok(out)
}

// One Relief type for the document, project files and carving: document.rs.
pub use crate::document::Relief;

/// The model turned so side `up` (0 +Z, 1 -Z, 2 +X, 3 -X, 4 +Y, 5 -Y) faces up, then `spin` quarter turns about Z.
pub fn oriented(tris: &[Triangle], up: u8, spin: u8) -> Vec<Triangle> {
    let turn = |p: Pt3| {
        let (x, y, z) = (p.x, p.y, p.z);
        let (x, y, z) = match up {
            1 => (x, -y, -z),
            2 => (-z, y, x),
            3 => (z, y, -x),
            4 => (x, -z, y),
            5 => (x, z, -y),
            _ => (x, y, z),
        };
        let (mut x, mut y) = (x, y);
        for _ in 0..spin % 4 {
            (x, y) = (-y, x);
        }
        Pt3 { x, y, z }
    };
    tris.iter().map(|t| Triangle { a: turn(t.a), b: turn(t.b), c: turn(t.c) }).collect()
}

/// The model as it lies on the board: `up` / `spin`, then the free turn `rot` (degrees about X, then Y, then Z)
pub fn posed(tris: &[Triangle], r: &Relief) -> Vec<Triangle> {
    let t = oriented(tris, r.up, r.spin);
    if r.rot == [0.0; 3] {
        return t;
    }
    let [a, b, c] = r.rot.map(|d| d.to_radians());
    let turn = |p: Pt3| {
        let (y, z) = (p.y * a.cos() - p.z * a.sin(), p.y * a.sin() + p.z * a.cos());
        let (x, z) = (p.x * b.cos() + z * b.sin(), -p.x * b.sin() + z * b.cos());
        let (x, y) = (x * c.cos() - y * c.sin(), x * c.sin() + y * c.cos());
        Pt3 { x, y, z }
    };
    t.iter().map(|q| Triangle { a: turn(q.a), b: turn(q.b), c: turn(q.c) }).collect()
}

/// How far the triangles reach along X, Y and Z, in their own units
pub fn extent(tris: &[Triangle]) -> [f64; 3] {
    let (mut lo, mut hi) = ([f64::MAX; 3], [f64::MIN; 3]);
    for q in tris.iter().flat_map(|t| [t.a, t.b, t.c]) {
        for (k, v) in [q.x, q.y, q.z].into_iter().enumerate() {
            (lo[k], hi[k]) = (lo[k].min(v), hi[k].max(v));
        }
    }
    if tris.is_empty() { [0.0; 3] } else { [0, 1, 2].map(|k| hi[k] - lo[k]) }
}

/// Inches per file unit for a model whose file doesn't say (STL, OBJ): millimetres, as nearly every CAD program
/// writes them, unless the model would then be under an inch and fits the board (`board` = its longer side) read
/// as inches. A guess: the 3D Models dialog lets the user say.
pub fn guess_unit(tris: &[Triangle], board: f64) -> f64 {
    let e = extent(tris);
    let big = e[0].max(e[1]).max(e[2]);
    if big / 25.4 < 1.0 && big <= board { 1.0 } else { 1.0 / 25.4 }
}

/// The model at `scale` inches per file unit, as it lies now (`posed`): width, height and depth follow its own
/// proportions. False when it has no size.
pub fn size_to(tris: &[Triangle], r: &mut Relief, scale: f64) -> bool {
    let e = extent(&posed(tris, r));
    if !(e[0] > 1e-9 && e[1] > 1e-9 && scale > 0.0) {
        return false;
    }
    (r.w, r.h) = (e[0] * scale, e[1] * scale);
    if e[2] > 1e-9 {
        r.depth = e[2] * scale;
    }
    true
}

/// "Lay flat on its biggest face" (inbox #236): the turn about X then Y (degrees, for `Relief::rot` with up = spin = 0)
/// that puts the largest flat face of the model (triangles whose normals agree within about 2°, by area) face down
/// on the board. None for an empty model.
pub fn lay_flat_angles(tris: &[Triangle]) -> Option<[f64; 3]> {
    // ponytail: bins normals on a 2° grid of (azimuth, elevation); a face split across a bin edge counts as two
    let mut bins: std::collections::HashMap<(i32, i32), (f64, [f64; 3])> = std::collections::HashMap::new();
    for t in tris {
        let (u, v) = ([t.b.x - t.a.x, t.b.y - t.a.y, t.b.z - t.a.z], [t.c.x - t.a.x, t.c.y - t.a.y, t.c.z - t.a.z]);
        let n = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
        let area = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
        if area < 1e-15 {
            continue;
        }
        let n = n.map(|c| c / area);
        let key = ((n[1].atan2(n[0]).to_degrees() / 2.0).round() as i32 % 180, (n[2].clamp(-1.0, 1.0).asin().to_degrees() / 2.0).round() as i32);
        let key = if key.1.abs() == 45 { (0, key.1) } else { key }; // straight up / down: one bin whatever the azimuth
        let e = bins.entry(key).or_insert((0.0, [0.0; 3]));
        e.0 += area;
        for (sum, c) in e.1.iter_mut().zip(n) {
            *sum += c * area;
        }
    }
    let (_, (_, n)) = bins.into_iter().max_by(|a, b| a.1 .0.total_cmp(&b.1 .0))?;
    let l = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
    let [x, y, z] = n.map(|c| c / l);
    // about X by a takes the normal into the XZ plane (z' = |(y, z)|); about Y by b then points it straight down
    let a = y.atan2(z);
    let z1 = y.hypot(z);
    let b = x.atan2(-z1);
    Some([a.to_degrees(), b.to_degrees(), 0.0].map(|d| if d.abs() < 1e-9 { 0.0 } else { d }))
}

impl Relief {
    /// the board level round the model: the top (a relief carved in), or the model's lowest point (a part cut free)
    pub fn outside(&self) -> f64 {
        if self.free { -self.depth } else { 0.0 }
    }
    pub fn at(&self, ix: i32, iy: i32) -> f32 {
        self.height[iy as usize * self.nx as usize + ix as usize]
    }
    /// surface z (<= 0) at a board point; outside the relief: 0 (uncut surface)
    pub fn surface_at(&self, px: f64, py: f64) -> f64 {
        if self.nx == 0 || px < self.x || py < self.y || px > self.x + self.w || py > self.y + self.h {
            return self.outside();
        }
        let ix = (((px - self.x) / self.w * self.nx as f64) as i32).clamp(0, self.nx - 1);
        let iy = (((py - self.y) / self.h * self.ny as f64) as i32).clamp(0, self.ny - 1);
        -self.depth * (1.0 - self.at(ix, iy) as f64)
    }
}

/// Rasterize triangles (any units/orientation: the XY bounding box is stretched onto the relief's rect, z is
/// normalized to 0..1) into `r.height` at roughly `cells` samples (C++ default 400000).
pub fn rasterize_relief(tris: &[Triangle], r: &mut Relief, cells: usize) {
    r.height.clear();
    r.nx = 0;
    r.ny = 0;
    if tris.is_empty() || r.w <= 0.0 || r.h <= 0.0 {
        return;
    }
    let (mut x0, mut y0, mut z0, mut x1, mut y1, mut z1) = (1e300_f64, 1e300_f64, 1e300_f64, -1e300_f64, -1e300_f64, -1e300_f64);
    for t in tris {
        for p in [t.a, t.b, t.c] {
            x0 = x0.min(p.x);
            x1 = x1.max(p.x);
            y0 = y0.min(p.y);
            y1 = y1.max(p.y);
            z0 = z0.min(p.z);
            z1 = z1.max(p.z);
        }
    }
    if x1 - x0 < 1e-12 || y1 - y0 < 1e-12 {
        return;
    }
    let aspect = r.w / r.h;
    // no side over 4000: the height map is drawn as a texture (GPUs refuse long sides; a long thin model did it)
    r.nx = (cells as f64 * aspect).sqrt().round().clamp(2.0, 4000.0) as i32;
    r.ny = (r.nx as f64 / aspect).round().clamp(2.0, 4000.0) as i32;
    r.height = vec![0.0; r.nx as usize * r.ny as usize]; // unmapped cells: base
    let zr = if z1 - z0 > 1e-12 { z1 - z0 } else { 1.0 };
    let (sx, sy) = (r.nx as f64 / (x1 - x0), r.ny as f64 / (y1 - y0));
    for t in tris {
        // triangle in cell coordinates
        let (mut ax, ay, mut bx, by, mut cx, cy) = ((t.a.x - x0) * sx, (t.a.y - y0) * sy, (t.b.x - x0) * sx, (t.b.y - y0) * sy, (t.c.x - x0) * sx, (t.c.y - y0) * sy);
        let (az, bz, cz) = ((t.a.z - z0) / zr, (t.b.z - z0) / zr, (t.c.z - z0) / zr);
        if r.mirror {
            let n = r.nx as f64;
            (ax, bx, cx) = (n - ax, n - bx, n - cx);
        }
        let ix0 = 0.max(ax.min(bx).min(cx).floor() as i32);
        let ix1 = (r.nx - 1).min(ax.max(bx).max(cx).ceil() as i32);
        let iy0 = 0.max(ay.min(by).min(cy).floor() as i32);
        let iy1 = (r.ny - 1).min(ay.max(by).max(cy).ceil() as i32);
        let det = (bx - ax) * (cy - ay) - (cx - ax) * (by - ay);
        if det.abs() < 1e-12 {
            continue;
        }
        for iy in iy0..=iy1 {
            for ix in ix0..=ix1 {
                let (px, py) = (ix as f64 + 0.5, iy as f64 + 0.5);
                let l1 = ((bx - px) * (cy - py) - (cx - px) * (by - py)) / det;
                let l2 = ((cx - px) * (ay - py) - (ax - px) * (cy - py)) / det;
                let l3 = 1.0 - l1 - l2;
                const EPS: f64 = -1e-6;
                if l1 < EPS || l2 < EPS || l3 < EPS {
                    continue;
                }
                let z = (l1 * az + l2 * bz + l3 * cz) as f32;
                let cell = &mut r.height[iy as usize * r.nx as usize + ix as usize];
                *cell = cell.max(z); // top-down z-buffer: the highest surface wins
            }
        }
    }
}

/// Tool tip height that just touches the surface anywhere under the cutter footprint at (x,y).
pub fn tip_height(r: &Relief, t: &Tool, x: f64, y: f64, allowance: f64) -> f64 {
    tip_up_to(r, t, x, y, allowance, 0.0)
}

/// `tip_height` for a caller that only asks whether the tip stays below `enough`: the search ends at the first cell that
/// holds it that high, so an answer of `enough` or more may be too low.
fn tip_up_to(r: &Relief, t: &Tool, x: f64, y: f64, allowance: f64, enough: f64) -> f64 {
    // the lowest the tip may go so that no part of the cutter dips below the (offset) surface
    // a tapered ball nose only needs the ring whose edge is still within the model's depth (its cone rises fast)
    let rad = t.reach(r.depth + allowance.abs() + 0.01);
    let ball = matches!(t.kind, ToolType::BallNose | ToolType::TaperedBall);
    let vee = t.kind == ToolType::VBit;
    let tan_half = if vee { (t.angle / 2.0 * PI / 180.0).tan() } else { 1.0 };
    let (cw, ch) = (r.w / r.nx as f64, r.h / r.ny as f64);
    let ix0 = ((x - rad - r.x) / cw).floor() as i32;
    let ix1 = ((x + rad - r.x) / cw).ceil() as i32;
    let iy0 = ((y - rad - r.y) / ch).floor() as i32;
    let iy1 = ((y + rad - r.y) / ch).ceil() as i32;
    let mut tip = r.surface_at(x, y) + allowance; // directly under the tip (d = 0, no drop): the exact lower bound
    // cutter height above its tip at distance d
    let drop = |d: f64| {
        if ball {
            t.ball_rise(d)
        } else if vee {
            d / tan_half
        } else {
            0.0
        }
    };
    let height = |h: f32| -r.depth * (1.0 - h as f64) + allowance;
    let outside = r.outside() + allowance;
    // The rows from the middle outwards: the highest cells for this tip are found early, and most of the others can then be
    // left out without working out their distance (the slow part). Only what can't change the answer is left out.
    let mid = (((y - r.y) / ch).floor() as i32).max(iy0).min(iy1);
    for k in 0..=2 * (iy1 - iy0) + 1 {
        if tip >= enough {
            break;
        }
        let iy = if k % 2 == 0 { mid - k / 2 } else { mid + k / 2 + 1 };
        if iy < iy0 || iy > iy1 {
            continue;
        }
        let cy = r.y + (iy as f64 + 0.5) * ch;
        let dy = (cy - y).abs();
        if dy > rad {
            continue;
        }
        // the cells of this row under the cutter, one more on either side for the rounding
        let half = (rad * rad - dy * dy).sqrt();
        let from = ix0.max(((x - half - r.x) / cw).floor() as i32 - 1);
        let to = ix1.min(((x + half - r.x) / cw).ceil() as i32 + 1);
        let on = iy >= 0 && iy < r.ny;
        let mut top = if !on || from < 0 || to >= r.nx { outside } else { f64::MIN };
        let (a, b) = (from.max(0), (to + 1).min(r.nx));
        if on && a < b {
            let row = iy as usize * r.nx as usize;
            top = top.max(height(r.height[row + a as usize..row + b as usize].iter().fold(f32::MIN, |m, &h| if h > m { h } else { m })));
        }
        if top - drop(dy) <= tip - 1e-9 {
            continue;
        }
        for ix in from..=to {
            let s = if !on || ix < 0 || ix >= r.nx { outside } else { height(r.at(ix, iy)) };
            if s <= tip {
                continue; // the cutter only rises away from its tip
            }
            let d = (r.x + (ix as f64 + 0.5) * cw - x).hypot(cy - y);
            if d <= rad {
                tip = tip.max(s - drop(d));
            }
        }
    }
    tip.min(0.0)
}

/// Drop points that stay on a straight line (within tol) so raster passes don't export every sample.
pub(crate) fn add_simplified(out: &mut Vec<Move>, pts: &[[f64; 3]], tol: f64) {
    if pts.is_empty() {
        return;
    }
    let mut anchor = 0;
    let lin = |p: &[f64; 3]| Move::linear(Some(p[0]), Some(p[1]), Some(p[2]));
    out.push(lin(&pts[0]));
    for i in 2..=pts.len() {
        // can we skip all points between anchor and i-1? check the max deviation of the intermediate points
        let mut ok = i < pts.len();
        if ok {
            let (a, b) = (pts[anchor], pts[i]);
            let (dx, dy, dz) = (b[0] - a[0], b[1] - a[1], b[2] - a[2]);
            let l2 = dx * dx + dy * dy + dz * dz;
            for p in &pts[anchor + 1..i] {
                let t = if l2 > 0.0 { clampf(((p[0] - a[0]) * dx + (p[1] - a[1]) * dy + (p[2] - a[2]) * dz) / l2, 0.0, 1.0) } else { 0.0 };
                let (ex, ey, ez) = (a[0] + dx * t - p[0], a[1] + dy * t - p[1], a[2] + dz * t - p[2]);
                if ex * ex + ey * ey + ez * ez > tol * tol {
                    ok = false;
                    break;
                }
            }
        }
        if !ok {
            anchor = i - 1;
            out.push(lin(&pts[anchor]));
        }
    }
    if anchor != pts.len() - 1 {
        out.push(lin(&pts[pts.len() - 1]));
    }
}

/// Raster passes over the relief with tool `t` into `tp`. Roughing: only where the surface is below `floor_z`, cut flat
/// at `floor_z`.
#[allow(clippy::too_many_arguments)]
/// `rest`: rest machining of one patch, the rows kept to its box (min x, min y, max x, max y)
/// `span`: the area the rows cover (kept on the board)
fn raster(r: &Relief, m: &Material, along_x: bool, sample: f64, inside_clip: &dyn Fn(f64, f64) -> bool, t: &Tool, step_frac: f64, tp: &mut Toolpath, allowance: f64, floor_z: f64, roughing: bool, rest: Option<Rect>, span: Rect) {
    raster_from(r, m, along_x, sample, inside_clip, t, step_frac, tp, allowance, floor_z, roughing, rest, span, 2, None)
}

/// `raster` that also cuts a stretch of `least` points; 1 = places the bit only fits in at one point.
/// `stock`: what stands (as last looked at from this floor) and the most of it to take at once: the bit stays higher where
/// there is more, and a way that can't stay down goes just over it, not up to the travel height
#[allow(clippy::too_many_arguments)]
fn raster_from(r: &Relief, m: &Material, along_x: bool, sample: f64, inside_clip: &dyn Fn(f64, f64) -> bool, t: &Tool, step_frac: f64, tp: &mut Toolpath, allowance: f64, floor_z: f64, roughing: bool, rest: Option<Rect>, span: Rect, least: usize, stock: Option<Guard>) {
    let step = 0.002_f64.max(clampf(step_frac, 0.02, 1.0) * t.cut_diameter());
    let mut u0 = if along_x { span.x0 } else { span.y0 };
    let mut u1 = if along_x { span.x1 } else { span.y1 };
    let mut v0 = if along_x { span.y0 } else { span.x0 };
    let mut v1 = if along_x { span.y1 } else { span.x1 };
    u0 = u0.max(0.0);
    v0 = v0.max(0.0);
    u1 = u1.min(if along_x { m.w } else { m.h });
    v1 = v1.min(if along_x { m.h } else { m.w });
    if let Some(b) = rest {
        let (bu0, bu1, bv0, bv1) = if along_x { (b.x0, b.x1, b.y0, b.y1) } else { (b.y0, b.y1, b.x0, b.x1) };
        (u0, u1, v0, v1) = (u0.max(bu0), u1.min(bu1), v0.max(bv0), v1.min(bv1));
        if u1 <= u0 || v1 <= v0 {
            return;
        }
    }
    let rest = rest.is_some();
    let rows = 1.max(((v1 - v0) / step).ceil() as i32);
    let cols = 2.max(((u1 - u0) / sample).ceil() as i32);
    let mut pieces: Vec<Vec<Vec<[f64; 3]>>> = vec![Vec::new(); rows as usize + 1]; // the stretches of every row
    let mut first = true;
    let mut cur = Pt::default();
    let mut flush = |row: i32, pts: &mut Vec<[f64; 3]>, tp: &mut Toolpath| {
        if pts.len() < if rest { 4 } else { least } {
            pts.clear();
            return;
        }
        if !rest {
            pieces[row as usize].push(std::mem::take(pts));
            return;
        }
        let st = pt(pts[0][0], pts[0][1]);
        if !first && dist(cur, st) > sample * 1.5 && dist(cur, st) <= REST_HOP {
            // hop just over what the bit would touch on the way (it's all finished or left on purpose), not up to the
            // retract height: rest stretches are many and short
            let n = (dist(cur, st) / sample).ceil().max(1.0) as usize;
            let top = (0..=n).map(|k| {
                let f = k as f64 / n as f64;
                tip_height(r, t, cur.x + (st.x - cur.x) * f, cur.y + (st.y - cur.y) * f, allowance)
            }).fold(f64::MIN, f64::max);
            let hop = (top + 0.02).min(m.retract_z);
            cut_to(tp, cur, Some(hop));
            cut_to(tp, st, Some(hop));
            cut_to(tp, st, Some(pts[0][2]));
        } else if first || dist(cur, st) > sample * 1.5 {
            // move over at the retract height
            if !first {
                rapid_to(tp, cur, Some(m.retract_z));
            }
            rapid_to(tp, st, Some(m.retract_z));
            cut_to(tp, st, Some(pts[0][2]));
        }
        add_simplified(&mut tp.moves, pts, 0.0005);
        cur = pt(pts[pts.len() - 1][0], pts[pts.len() - 1][1]);
        first = false;
        pts.clear();
    };
    let mut looked = 0; // points along the rows (24 bytes each until the rows are joined): five to a move
    for row in 0..=rows {
        if crate::cam::too_many(looked / 5) {
            return;
        }
        let v = v0 + (v1 - v0) * row as f64 / rows as f64;
        let fwd = row % 2 == 0;
        let mut pts: Vec<[f64; 3]> = Vec::new();
        for c in 0..=cols {
            let u = if fwd { u0 + (u1 - u0) * c as f64 / cols as f64 } else { u1 - (u1 - u0) * c as f64 / cols as f64 };
            let (x, y) = if along_x { (u, v) } else { (v, u) };
            if !inside_clip(x, y) {
                flush(row, &mut pts, tp);
                continue;
            }
            let mut z = tip_up_to(r, t, x, y, allowance, if roughing { floor_z.min(0.0) } else { 0.0 });
            if roughing {
                if z >= floor_z - 1e-6 {
                    flush(row, &mut pts, tp); // nothing to remove at this layer here
                    continue;
                }
                z = stock.map_or(floor_z, |g| g.z(x, y).max(floor_z));
            }
            pts.push([x, y, z]);
            looked += 1;
        }
        flush(row, &mut pts, tp);
    }
    if !first {
        rapid_to(tp, cur, Some(m.retract_z));
    }
    if rest {
        return;
    }
    // On to the nearest stretch of the rows beside this one, staying down; when none can be reached that way, a lift
    // and the nearest stretch left (inbox #471: every row used to end with a lift)
    let way = Way { r, t, inside_clip, sample, allowance, floor: if roughing { floor_z } else { f64::MIN }, reach: step * 1.5 + 2.0 * t.cut_diameter(), rise: if roughing { ROUGH_RISE } else { t.cut_diameter() }, stock };
    let mut cur: Option<(usize, [f64; 3])> = None;
    loop {
        let ends = |row: usize, from: [f64; 3]| {
            let near = move |p: [f64; 3]| (p[0] - from[0]).hypot(p[1] - from[1]);
            pieces[row].iter().enumerate().flat_map(move |(k, p)| [(near(p[0]), row, k, false), (near(p[p.len() - 1]), row, k, true)])
        };
        let mut link = None;
        let next = match cur {
            None => (0..pieces.len()).find(|&row| !pieces[row].is_empty()).map(|row| (row, 0, false)),
            Some((row, from)) => {
                let mut beside: Vec<_> = (row.saturating_sub(1)..=(row + 1).min(pieces.len() - 1)).flat_map(|q| ends(q, from)).filter(|e| e.0 <= way.reach).collect();
                beside.sort_by(|a, b| a.0.total_cmp(&b.0));
                let down = beside.into_iter().find_map(|(_, q, k, back)| {
                    let p = &pieces[q][k];
                    link = way.down(from, if back { p[p.len() - 1] } else { p[0] });
                    link.is_some().then_some((q, k, back))
                });
                down.or_else(|| (0..pieces.len()).flat_map(|q| ends(q, from)).min_by(|a, b| a.0.total_cmp(&b.0)).map(|(_, q, k, back)| (q, k, back)))
            }
        };
        let Some((row, k, back)) = next else { break };
        let mut pts = pieces[row].remove(k);
        if back {
            pts.reverse();
        }
        let over = stock.filter(|_| link.is_none()).zip(cur).and_then(|(g, (_, c))| g.0.over(r, t, c, pts[0]));
        go(tp, m, cur.map(|c| c.1), link, over, &pts);
        if crate::cam::too_many(tp.moves.len()) {
            return;
        }
        cur = Some((row, pts[pts.len() - 1]));
    }
    if let Some((_, c)) = cur {
        rapid_to(tp, pt(c[0], c[1]), Some(m.retract_z));
    }
}

/// `Way::rise` when roughing (in)
const ROUGH_RISE: f64 = 0.02;

/// How the bit gets from one 3D cut to the next without lifting: a short straight way with the bit riding on the model
/// (its true shape, plus the allowance), or at the roughing layer's floor where the model is lower. So it never goes
/// deeper than the cuts themselves would there.
struct Way<'a> {
    r: &'a Relief,
    t: &'a Tool,
    inside_clip: &'a dyn Fn(f64, f64) -> bool,
    sample: f64,
    allowance: f64,
    /// roughing: the layer's floor; finishing: f64::MIN
    floor: f64,
    /// longest way without a lift (in)
    reach: f64,
    /// highest climb on the way without a lift (in); roughing: small, the wood on a rise stands several layers high
    rise: f64,
    stock: Option<Guard<'a>>,
}

/// What stands, and the most of it the bit may take at once (in)
type Guard<'a> = (&'a Stock, f64);
trait Lowest {
    /// how low the bit may come here
    fn z(&self, x: f64, y: f64) -> f64;
}
impl Lowest for Guard<'_> {
    fn z(&self, x: f64, y: f64) -> f64 {
        self.0.near(x, y) - self.1
    }
}

impl Way<'_> {
    fn z(&self, x: f64, y: f64) -> f64 {
        tip_height(self.r, self.t, x, y, self.allowance).max(self.floor).max(self.stock.map_or(f64::MIN, |g| g.z(x, y)))
    }
    /// The points from `a` to `b`; None = lift instead (too far, outside the area to machine, or over too much of a rise).
    /// Each is as high as the model needs half a sample either side of it, so the straight moves between them clear it.
    fn down(&self, a: [f64; 3], b: [f64; 3]) -> Option<Vec<[f64; 3]>> {
        let d = (b[0] - a[0]).hypot(b[1] - a[1]);
        if d > self.reach {
            return None;
        }
        let n = (d / self.sample).ceil().max(1.0) as usize;
        let at = |k: usize| (a[0] + (b[0] - a[0]) * k as f64 / (2 * n) as f64, a[1] + (b[1] - a[1]) * k as f64 / (2 * n) as f64);
        let top = a[2].max(b[2]) + self.rise;
        let z: Vec<f64> = (0..=2 * n).map(|k| {
            let (x, y) = at(k);
            // the ends are cut points already: only the way between them needs the area test
            let z = (k == 0 || k == 2 * n || (self.inside_clip)(x, y)).then(|| self.z(x, y))?;
            (z <= top).then_some(z)
        }).collect::<Option<_>>()?;
        Some((0..=2 * n).step_by(2).map(|k| [at(k).0, at(k).1, z[k.saturating_sub(1)].max(z[k]).max(z[(k + 1).min(2 * n)])]).collect())
    }
}

/// Cut `pts`, reached from `cur` along `link`, or (None) just over the wood at the height `over`, or (None) over a lift to
/// the retract height and a plunge.
fn go(tp: &mut Toolpath, m: &Material, cur: Option<[f64; 3]>, link: Option<Vec<[f64; 3]>>, over: Option<f64>, pts: &[[f64; 3]]) {
    match (cur, link) {
        (Some(c), None) if over.is_some_and(|h| h < m.retract_z) => {
            let st = pt(pts[0][0], pts[0][1]);
            cut_to(tp, pt(c[0], c[1]), over);
            cut_to(tp, st, over);
            cut_to(tp, st, Some(pts[0][2]));
        }
        (Some(c), Some(link)) => {
            let mut way = vec![c];
            way.extend(link);
            way.push(pts[0]);
            add_simplified(&mut tp.moves, &way, 0.0005);
        }
        (cur, _) => {
            if let Some(c) = cur {
                rapid_to(tp, pt(c[0], c[1]), Some(m.retract_z));
            }
            let st = pt(pts[0][0], pts[0][1]);
            rapid_to(tp, st, Some(m.retract_z));
            cut_to(tp, st, Some(pts[0][2]));
        }
    }
    add_simplified(&mut tp.moves, pts, 0.0005);
}

/// Laps (closed, the first point again at the end) in the order given, each starting where the last one ended nearest.
fn cut_laps(way: &Way, m: &Material, laps: impl Iterator<Item = Vec<Pt>>, tp: &mut Toolpath) {
    let mut cur: Option<[f64; 3]> = None;
    for mut lap in laps {
        if let Some(c) = cur {
            let h = crate::geom::nearest(&crate::geom::make_polyline(&lap, false), pt(c[0], c[1]));
            let k = h.seg.min(lap.len() - 2);
            let st = crate::geom::lerp(lap[k], lap[k + 1], h.t);
            lap.pop();
            let n = lap.len();
            lap.rotate_left((k + 1) % n);
            lap.insert(0, st);
            lap.push(st);
        }
        let mut pts: Vec<[f64; 3]> = Vec::new();
        for w in lap.windows(2) {
            let n = ((dist(w[0], w[1]) / way.sample).ceil() as usize).max(1);
            pts.extend((0..n).map(|j| crate::geom::lerp(w[0], w[1], j as f64 / n as f64)).map(|q| [q.x, q.y, way.z(q.x, q.y)]));
        }
        pts.push(pts[0]);
        let link = cur.and_then(|c| way.down(c, pts[0]));
        let over = way.stock.filter(|_| link.is_none()).zip(cur).and_then(|(g, c)| g.0.over(way.r, way.t, c, pts[0]));
        go(tp, m, cur, link, over, &pts);
        if crate::cam::too_many(tp.moves.len()) {
            return;
        }
        cur = Some(pts[0]);
    }
    if let Some(c) = cur {
        rapid_to(tp, pt(c[0], c[1]), Some(m.retract_z));
    }
}

/// The bit-tip surface on a grid, for roughing in laps: at each layer the bit may go where this is under the floor.
struct Tips {
    x0: f64,
    y0: f64,
    gx: f64,
    gy: f64,
    nx: usize,
    ny: usize,
    /// with a row of "never" all round, so every outline closes
    tip: Vec<f64>,
}

impl Tips {
    fn new(r: &Relief, m: &Material, t: &Tool, allowance: f64, sample: f64, span: Rect, inside_clip: &dyn Fn(f64, f64) -> bool) -> Option<Tips> {
        let (x0, y0, x1, y1) = (span.x0.max(0.0), span.y0.max(0.0), span.x1.min(m.w), span.y1.min(m.h));
        if x1 <= x0 || y1 <= y0 {
            return None;
        }
        let g = sample.max(((x1 - x0) * (y1 - y0) / crate::waterline::MAX_GRID).sqrt());
        let (cx, cy) = (((x1 - x0) / g).ceil(), ((y1 - y0) / g).ceil());
        let (gx, gy) = ((x1 - x0) / cx, (y1 - y0) / cy);
        let (nx, ny) = (cx as usize + 3, cy as usize + 3);
        let tip = (0..nx * ny).map(|k| {
            let (i, j) = (k % nx, k / nx);
            let (x, y) = (x0 + (i as f64 - 1.0) * gx, y0 + (j as f64 - 1.0) * gy);
            if i == 0 || j == 0 || i == nx - 1 || j == ny - 1 || !inside_clip(x, y) { 1e9 } else { tip_height(r, t, x, y, allowance) }
        }).collect();
        Some(Tips { x0: x0 - gx, y0: y0 - gy, gx, gy, nx, ny, tip })
    }
    /// The laps that clear the layer down to `floor`, `step` apart; the outermost `off` cells inside the outline, which the
    /// grid only places to within a cell.
    /// `need`: only where this layer still finds wood (None = everywhere).
    fn laps(&self, floor: f64, step: f64, climb: bool, off: f64, need: Option<&dyn Fn(f64, f64) -> bool>) -> Vec<Vec<Pt>> {
        let some;
        let tip = match need {
            None => &self.tip,
            Some(need) => {
                some = (0..self.tip.len()).map(|k| if self.tip[k] < floor && !need(self.x0 + (k % self.nx) as f64 * self.gx, self.y0 + (k / self.nx) as f64 * self.gy) { 1e9 } else { self.tip[k] }).collect();
                &some
            }
        };
        let outlines: Vec<Vec<Pt>> = crate::waterline::contours(tip, self.nx, self.ny, floor - 1e-6)
            .into_iter()
            .map(|(p, _)| p.into_iter().map(|q| pt(self.x0 + q.x * self.gx, self.y0 + q.y * self.gy)).collect())
            .collect();
        crate::cam::clearing_rings(&outlines, off * self.gx.max(self.gy), step, climb)
    }
}

fn rect_contour(x0: f64, y0: f64, x1: f64, y1: f64) -> Contour {
    crate::geom::make_polyline(&[pt(x0, y0), pt(x1, y0), pt(x1, y1), pt(x0, y1)], true)
}

/// Offset finishing (VCarve / Fusion "3D contour", inbox #236): laps that follow the region's outline, each a stepover
/// further in, the bit riding the model's surface; outermost lap first.
fn laps(way: &Way, m: &Material, region: &[Contour], step_frac: f64, tp: &mut Toolpath) {
    let step = 0.002_f64.max(clampf(step_frac, 0.02, 1.0) * way.t.cut_diameter());
    let start = crate::vecops::same_direction(region);
    let mut all: Vec<Vec<Pt>> = Vec::new();
    // ponytail: at most 4,000 laps (a board-wide area at a tiny stepover); more would stop short of the middle
    for k in 0..4000 {
        let rings = if k == 0 { start.clone() } else { crate::vecops::offset_contours(&start, -(k as f64) * step, true) };
        if rings.is_empty() {
            break;
        }
        for c in rings.iter().filter(|c| c.closed) {
            let mut poly = flatten(c, 0.001);
            if poly.len() < 3 {
                continue;
            }
            if dist(poly[0], poly[poly.len() - 1]) > 1e-9 {
                poly.push(poly[0]);
            }
            all.push(poly);
        }
    }
    cut_laps(way, m, all.into_iter(), tp);
}

/// Closed vectors flattened, with their boxes: the even-odd "inside" test for a machining boundary (none = all)
struct Clip(Vec<(Vec<Pt>, Rect)>);

impl Clip {
    fn new(boundary: &[Contour]) -> Clip {
        Clip(
            boundary
                .iter()
                .filter(|c| c.closed)
                .map(|c| flatten(c, 0.002))
                .filter(|p| p.len() >= 3)
                .map(|pts| {
                    let mut b = Rect::default();
                    for &q in &pts {
                        b.add(q);
                    }
                    (pts, b)
                })
                .collect(),
        )
    }
    fn inside(&self, x: f64, y: f64) -> bool {
        self.0.is_empty() || self.0.iter().filter(|(p, b)| x >= b.x0 && x <= b.x1 && y >= b.y0 && y <= b.y1 && crate::geom::point_in_poly(pt(x, y), p.len(), |i| (p[i].x, p[i].y))).count() % 2 == 1
    }
}

/// An earlier 3D finishing toolpath on the same model, for rest machining: its bit and the vectors that limited it
pub struct Earlier {
    pub tool: Tool,
    pub boundary: Vec<Contour>,
}

/// How far the cutter is above its tip, `d` off its axis
fn rise(t: &Tool, d: f64) -> f64 {
    match t.kind {
        ToolType::BallNose | ToolType::TaperedBall => t.ball_rise(d),
        ToolType::VBit => d / (t.angle / 2.0 * PI / 180.0).tan(),
        _ => 0.0,
    }
}

/// The wood that still has to go, as one bit meets it: how low its tip can come at each point before it touches any.
/// The wood is what the cuts so far leave in the simulator (`cut` adds more), so uneven pass depths, allowances and narrow
/// places need no rules of their own.
struct Stock {
    x0: f64,
    y0: f64,
    s: f64,
    nx: usize,
    ny: usize,
    hf: crate::sim::HeightField,
    /// the model's surface, the highest in each cell; and what the 3D toolpaths above this one leave at most (0 = the board)
    model: Vec<f32>,
    left: Vec<f32>,
    /// round the axis, row by row: rows away, the first cell in that row, and how far the cutter is above its tip from
    /// there on. A cell less than the bit's radius: seen from
    /// the grid point next to a cut, a rim that the cut could not reach would stand for ever, and the bit would never be
    /// let down there (a slanted slot it only just fits in was then cut in one go, 5 mm at once)
    ring: Vec<(i64, i64, Vec<f32>)>,
    /// NEVER = no wood in reach
    top: Vec<f32>,
}
const NEVER: f32 = -1e9;
/// wood thinner than this over the model is no reason for a pass (in)
const STOCK_TOL: f64 = 0.003;

impl Stock {
    fn new(r: &Relief, m: &Material, t: &Tool, done: &[(&Toolpath, &Tool)], rest: Option<&RestMask>, sample: f64, span: Rect) -> Stock {
        let rad = t.reach(r.depth + 0.01);
        // the wood beside the area counts as well: a bit's radius more all round
        let (x0, y0, x1, y1) = ((span.x0 - rad).max(0.0), (span.y0 - rad).max(0.0), (span.x1 + rad).min(m.w), (span.y1 + rad).min(m.h));
        let area = ((x1 - x0) * (y1 - y0)).max(1e-6);
        let s = sample.max((area / 1.2e6).sqrt()).max(rad / 12.0);
        let (nx, ny) = (((x1 - x0) / s).ceil().max(1.0) as usize + 1, ((y1 - y0) / s).ceil().max(1.0) as usize + 1);
        let res = (s / 2.0).max((area / 1.5e6).sqrt());
        let (hx, hy) = (((x1 - x0) / res).ceil().max(1.0) as i32, ((y1 - y0) / res).ceil().max(1.0) as i32);
        let at = |k: usize| (x0 + (k % nx) as f64 * s, y0 + (k / nx) as f64 * s);
        let k = (rad / s).ceil() as i64;
        let mut st = Stock {
            x0,
            y0,
            s,
            nx,
            ny,
            hf: crate::sim::HeightField { nx: hx, ny: hy, res, x0, y0, depth: vec![0.0; hx as usize * hy as usize] },
            model: (0..nx * ny).map(|k| AROUND.iter().map(|d| r.surface_at(at(k).0 + d.0 * s, at(k).1 + d.1 * s)).fold(f64::MIN, f64::max) as f32).collect(),
            left: (0..nx * ny).map(|k| rest.map_or(0.0, |q| q.left_at(at(k).0, at(k).1)) as f32).collect(),
            ring: (-k..=k)
                .filter_map(|dj| {
                    let away = |di: i64| (di as f64).hypot(dj as f64) * s;
                    let row: Vec<i64> = (-k..=k).filter(|&di| away(di) <= (rad - s).max(0.6 * rad)).collect();
                    Some((dj, *row.first()?, row.iter().map(|&di| rise(t, away(di)) as f32).collect()))
                })
                .collect(),
            top: Vec::new(),
        };
        for (tp, t) in done {
            st.cut(&tp.moves, t);
        }
        st
    }
    /// These moves (from the travel height on) take their wood away.
    fn cut(&mut self, moves: &[Move], t: &Tool) {
        let (mut p, mut have) = ([0.0; 3], false);
        for mv in moves {
            let q = [mv.x.unwrap_or(p[0]), mv.y.unwrap_or(p[1]), mv.z.unwrap_or(p[2])];
            if have && mv.kind != crate::job::MoveType::Rapid {
                crate::sim::sim_stamp(&mut self.hf, t, p[0], p[1], p[2], q[0], q[1], q[2]);
            }
            (p, have) = (q, true);
        }
    }
    /// Looks at the wood above `z`; `at` answers from it until the next look.
    fn look(&mut self, z: f64) {
        self.top.clear();
        self.top.resize(self.nx * self.ny, NEVER);
        for n in 0..self.nx * self.ny {
            let (i, j) = ((n % self.nx) as i64, (n / self.nx) as i64);
            let wood = (-self.hf.sample(self.x0 + i as f64 * self.s, self.y0 + j as f64 * self.s)).min(self.left[n]);
            if wood as f64 <= z || wood <= self.model[n] + STOCK_TOL as f32 {
                continue;
            }
            for (dj, di, up) in &self.ring {
                let (qi, qj) = (i + di, j + dj);
                let (from, to) = (qi.max(0), (qi + up.len() as i64).min(self.nx as i64));
                if qj < 0 || qj >= self.ny as i64 || from >= to {
                    continue;
                }
                // whole rows at a time, so that the processor takes several cells at once
                let row = qj as usize * self.nx;
                for (c, up) in self.top[row + from as usize..row + to as usize].iter_mut().zip(&up[(from - qi) as usize..]) {
                    let v = wood - up;
                    *c = if v > *c { v } else { *c };
                }
            }
        }
    }
    /// The height at which `t` gets from `a` to `b` over the wood and the model, None = too far for the feed rate. After
    /// `look` at the layer both are on: what is lower than that is not in the way.
    fn over(&self, r: &Relief, t: &Tool, a: [f64; 3], b: [f64; 3]) -> Option<f64> {
        let d = (b[0] - a[0]).hypot(b[1] - a[1]);
        (d <= HOP).then(|| {
            let n = (2.0 * d / self.s).ceil().max(1.0) as usize;
            (0..=n).map(|k| k as f64 / n as f64).map(|f| (a[0] + (b[0] - a[0]) * f, a[1] + (b[1] - a[1]) * f)).map(|(x, y)| self.at(x, y).max(tip_height(r, t, x, y, 0.0))).fold(a[2].max(b[2]), f64::max) + 0.02
        })
    }
    /// at the point nearest (x, y)
    fn near(&self, x: f64, y: f64) -> f64 {
        let (i, j) = (((x - self.x0) / self.s).round(), ((y - self.y0) / self.s).round());
        if i >= 0.0 && j >= 0.0 && (i as usize) < self.nx && (j as usize) < self.ny { self.top[j as usize * self.nx + i as usize] as f64 } else { NEVER as f64 }
    }
    /// the highest of the points round (x, y): rather a pass too many than one too deep
    fn at(&self, x: f64, y: f64) -> f64 {
        let (i, j) = (((x - self.x0) / self.s).floor(), ((y - self.y0) / self.s).floor());
        let get = |i: f64, j: f64| if i >= 0.0 && j >= 0.0 && (i as usize) < self.nx && (j as usize) < self.ny { self.top[j as usize * self.nx + i as usize] } else { NEVER };
        get(i, j).max(get(i + 1.0, j)).max(get(i, j + 1.0)).max(get(i + 1.0, j + 1.0)) as f64
    }
}
/// a way over the wood at the cutting feed is quicker than a lift up to about here (in)
const HOP: f64 = 1.0;
/// a cell's middle, corners and sides
const AROUND: [(f64, f64); 9] = [(0.0, 0.0), (-0.5, -0.5), (0.5, -0.5), (-0.5, 0.5), (0.5, 0.5), (0.5, 0.0), (-0.5, 0.0), (0.0, 0.5), (0.0, -0.5)];

/// Rest machining: a grid over the model marking where bit `t` reaches material the `earlier` bits left (each placed
/// on every grid point of its area, the reach of its edge, not its scallops), widened by `t`'s radius
struct RestMask {
    x0: f64,
    y0: f64,
    s: f64,
    nx: usize,
    ny: usize,
    /// patch number + 1 per grid point (0 = nothing to cut)
    patch: Vec<u32>,
    /// what the earlier bits leave standing (board top = 0)
    left: Vec<f64>,
    /// each patch's box (board inches)
    boxes: Vec<Rect>,
    /// each patch: rows along X give fewer separate stretches than rows along Y (fewer lifts and plunges)
    along_x: Vec<bool>,
}

/// leftover thinner than this is not worth a pass (in)
const REST_TOL: f64 = 0.002;
/// a stretch of leftover is cut only when it is this thick somewhere (in)
const REST_SEED: f64 = 0.008;

/// 8-connected groups of the `on` points of an `nx` × `ny` grid: group number (1…) per point, 0 = off; and how many
fn patches(on: &[bool], nx: usize, ny: usize) -> (Vec<u32>, usize) {
    let mut id = vec![0u32; on.len()];
    let mut count = 0;
    for start in 0..on.len() {
        if !on[start] || id[start] > 0 {
            continue;
        }
        count += 1;
        id[start] = count as u32;
        let mut todo = vec![start];
        while let Some(n) = todo.pop() {
            let (i, j) = ((n % nx) as i64, (n / nx) as i64);
            for (di, dj) in [(-1, -1), (0, -1), (1, -1), (-1, 0), (1, 0), (-1, 1), (0, 1), (1, 1)] {
                let (qi, qj) = (i + di, j + dj);
                if qi >= 0 && qj >= 0 && (qi as usize) < nx && (qj as usize) < ny {
                    let q = qj as usize * nx + qi as usize;
                    if on[q] && id[q] == 0 {
                        id[q] = count as u32;
                        todo.push(q);
                    }
                }
            }
        }
    }
    (id, count)
}
/// rest machining: stretches closer than this are linked by a low hop over the finished surface instead of a lift to
/// the retract height and a slow plunge (in); each patch is cut on its own, so its rows follow on closely
const REST_HOP: f64 = 0.15;

impl RestMask {
    fn new(r: &Relief, m: &Material, t: &Tool, earlier: &[Earlier]) -> RestMask {
        RestMask::after(r, m, t, earlier, None)
    }
    /// `rough`: between roughing bits, which all stay this allowance off the model (what is thinner is left to the finishing)
    fn after(r: &Relief, m: &Material, t: &Tool, earlier: &[Earlier], rough: Option<f64>) -> RestMask {
        let allowance = rough.unwrap_or(0.0);
        let seed = REST_SEED.max(allowance);
        let pad = t.cut_diameter() / 2.0;
        let (x0, y0) = ((r.x - pad).max(0.0), (r.y - pad).max(0.0));
        let (x1, y1) = ((r.x + r.w + pad).min(m.w), (r.y + r.h + pad).min(m.h));
        // fine enough that a groove the new bit fits in gets a point, and that an earlier ball's own rounding between
        // points stays under the tolerance; ≤ 2 M points
        let ball = earlier.iter().map(|e| e.tool.cut_diameter() / 2.0).fold(f64::MAX, f64::min);
        let cell = (r.w / r.nx.max(1) as f64).min(r.h / r.ny.max(1) as f64);
        let s = (t.cut_diameter() / 2.0).min((4.0 * ball * REST_TOL).sqrt()).max(cell).max(((x1 - x0) * (y1 - y0) / 2.0e6).sqrt()).max(0.002);
        let (nx, ny) = (((x1 - x0) / s).ceil() as usize + 1, ((y1 - y0) / s).ceil() as usize + 1);
        let at = |i: usize, j: usize| (x0 + i as f64 * s, y0 + j as f64 * s);
        // what the earlier bits leave: board top (0) until one comes down lower
        let mut left = vec![0.0_f64; nx * ny];
        for e in earlier {
            let clip = Clip::new(&e.boundary);
            let reach = e.tool.reach(r.depth + 0.01);
            let k = (reach / s).ceil() as i64;
            let ring: Vec<(i64, i64, f64)> = (-k..=k).flat_map(|dj| (-k..=k).map(move |di| (di, dj))).filter_map(|(di, dj)| {
                let d = (di as f64).hypot(dj as f64) * s;
                (d <= reach).then(|| (di, dj, if rough.is_some() { rise(&e.tool, d) } else { e.tool.ball_rise(d) }))
            }).collect();
            for j in 0..ny {
                for i in 0..nx {
                    let (x, y) = at(i, j);
                    if !clip.inside(x, y) {
                        continue;
                    }
                    let z = tip_height(r, &e.tool, x, y, allowance);
                    for &(di, dj, rise) in &ring {
                        let (qi, qj) = (i as i64 + di, j as i64 + dj);
                        if qi >= 0 && qj >= 0 && (qi as usize) < nx && (qj as usize) < ny {
                            let c = &mut left[qj as usize * nx + qi as usize];
                            *c = c.min(z + rise);
                        }
                    }
                }
            }
        }
        // where the new bit's tip gets lower than that: stretches that somewhere go deeper than REST_SEED (a model's
        // stair-stepped slopes leave specks just over the tolerance everywhere), then widened by its radius
        let dz: Vec<f64> = (0..nx * ny).map(|n| {
            let (x, y) = at(n % nx, n / nx);
            left[n] - tip_height(r, t, x, y, allowance)
        }).collect();
        let (blobs, count) = patches(&dz.iter().map(|&d| d > REST_TOL).collect::<Vec<_>>(), nx, ny);
        let mut deep = vec![false; count + 1];
        for n in 0..nx * ny {
            deep[blobs[n] as usize] |= dz[n] > seed;
        }
        let k = (pad / s).ceil() as i64 + 1;
        let mut on = vec![false; nx * ny];
        for n in (0..nx * ny).filter(|&n| blobs[n] > 0 && deep[blobs[n] as usize]) {
            let (i, j) = ((n % nx) as i64, (n / nx) as i64);
            for dj in -k..=k {
                for di in -k..=k {
                    let (qi, qj) = (i + di, j + dj);
                    if di * di + dj * dj <= k * k && qi >= 0 && qj >= 0 && (qi as usize) < nx && (qj as usize) < ny {
                        on[qj as usize * nx + qi as usize] = true;
                    }
                }
            }
        }
        // separate patches, each cut on its own
        let (patch, count) = patches(&on, nx, ny);
        let mut boxes = vec![Rect::default(); count];
        for n in (0..nx * ny).filter(|&n| patch[n] > 0) {
            let (x, y) = at(n % nx, n / nx);
            boxes[patch[n] as usize - 1].add(pt(x - s, y - s));
            boxes[patch[n] as usize - 1].add(pt(x + s, y + s));
        }
        // per patch, the row direction that crosses its edges least often (a long narrow groove is cut along itself)
        let (mut cross_x, mut cross_y) = (vec![0usize; count], vec![0usize; count]);
        for n in (0..nx * ny).filter(|&n| patch[n] > 0) {
            let id = patch[n] as usize - 1;
            if n % nx == 0 || patch[n - 1] != patch[n] {
                cross_x[id] += 1;
            }
            if n < nx || patch[n - nx] != patch[n] {
                cross_y[id] += 1;
            }
        }
        let along_x = cross_x.iter().zip(&cross_y).map(|(x, y)| x <= y).collect();
        RestMask { x0, y0, s, nx, ny, patch, left, boxes, along_x }
    }
    fn cell(&self, x: f64, y: f64) -> Option<usize> {
        let (i, j) = (((x - self.x0) / self.s).round(), ((y - self.y0) / self.s).round());
        (i >= 0.0 && j >= 0.0 && (i as usize) < self.nx && (j as usize) < self.ny).then(|| j as usize * self.nx + i as usize)
    }
    fn at(&self, x: f64, y: f64) -> u32 {
        self.cell(x, y).map_or(0, |k| self.patch[k])
    }
    fn left_at(&self, x: f64, y: f64) -> f64 {
        self.cell(x, y).map_or(0.0, |k| self.left[k])
    }
}

/// op fields used: stepover (finish, fraction of diameter), raster_angle (0 along X, 90 along Y), rough/rough_stepdown/
/// rough_stepover (layered roughing with rough_tool, leaving op.allowance), name.
/// `boundary`: optional closed vectors; when given, only the area inside them is machined.
pub fn generate_relief(op: &Op, finish_tool: &Tool, rough_tool: Option<&Tool>, r: &Relief, m: &Material, boundary: Option<&[Contour]>) -> CamResult {
    generate_relief_rest(op, finish_tool, rough_tool, &[], r, m, boundary, None)
}

/// `generate_relief` with rest machining: `rest` = the earlier 3D finishing toolpaths on this model (`op.rest` set);
/// the finishing pass then only cuts where they left material this bit reaches
///
/// `more`: roughing bits after `rough_tool` (index, bit; `op.clear_down` = their pass depths): each clears, layer by
/// layer, only where the ones before could not reach. `op.finish_down`: no finishing cut meets more wood than that:
/// deeper places are first cut down in steps by the finishing bit. Without either, nothing changes (byte for byte).
#[allow(clippy::too_many_arguments)]
pub fn generate_relief_rest(op: &Op, finish_tool: &Tool, rough_tool: Option<&Tool>, more: &[(i32, &Tool)], r: &Relief, m: &Material, boundary: Option<&[Contour]>, rest: Option<&[Earlier]>) -> CamResult {
    let mut res = CamResult::default();
    if r.nx == 0 {
        res.warnings.push(format!("{}: relief has no model loaded", op.name));
        return res;
    }
    let picked = boundary.is_some_and(|b| b.iter().any(|c| c.closed));
    // where to machine (inbox #236): picked boundary vectors, else the model's box, its outline or the whole board,
    // each widened by the finishing bit's radius so the edges get finished
    let rad = finish_tool.cut_diameter() / 2.0;
    let board = Rect { x0: 0.0, y0: 0.0, x1: m.w, y1: m.h };
    let box_for = |rad: f64| Rect { x0: r.x - rad, y0: r.y - rad, x1: r.x + r.w + rad, y1: r.y + r.h + rad };
    let model_box = box_for(rad);
    let area: Vec<Contour> = if picked {
        boundary.unwrap_or(&[]).iter().filter(|c| c.closed).cloned().collect()
    } else if op.relief_area == 1 {
        crate::vecops::offset_contours(&crate::vecops::same_direction(&outline(r)), rad, true)
    } else {
        Vec::new()
    };
    let span = if op.relief_area == 2 && !picked { board } else { model_box };
    let clip = Clip::new(&area);
    let inside_clip = |x: f64, y: f64| clip.inside(x, y);
    if r.depth > m.t + 1e-9 {
        res.warnings.push(format!("{}: relief is deeper than the material", op.name));
    }
    let sample = 0.004_f64.max((r.w / r.nx as f64).min(r.h / r.ny as f64)); // along-line sampling
    let along_x = op.raster_angle % 180 == 0;
    if let (true, Some(rt)) = (op.rough, rough_tool) {
        let mut rough = Toolpath { name: format!("{} [rough]", op.name), tool: op.clear_tool, feed_xy: rt.feed_xy, feed_z: rt.feed_z, moves: Vec::new(), comp: 0, plug: false, from_above: false, planned: false };
        let sd = crate::cam::step_down(op.rough_stepdown, rt); // never 0: z -= 0 looped for ever
        let span = if op.relief_area == 2 && !picked { board } else { box_for(rt.cut_diameter() / 2.0) };
        let tips = (op.rough_way == 1).then(|| Tips::new(r, m, rt, op.allowance, sample, span, &inside_clip)).flatten();
        // laps wider apart than half the bit would leave wood standing in the corners and the middle
        let step = 0.002_f64.max(clampf(op.rough_stepover, 0.02, 0.5) * rt.cut_diameter());
        // with the settings that count on it, the last layer goes down to the allowance whatever the pass depth;
        // before them it was left out when the depth didn't divide evenly
        let to_floor = !more.is_empty() || op.finish_down > 0.0;
        let mut z = -sd;
        while !to_floor && z > -r.depth - 1e-9 {
            if let Some(tips) = &tips {
                let floor = z.max(-r.depth);
                let way = Way { r, t: rt, inside_clip: &inside_clip, sample, allowance: op.allowance, floor, reach: step * 1.5 + 2.0 * rt.cut_diameter(), rise: ROUGH_RISE, stock: None };
                cut_laps(&way, m, tips.laps(floor, step, op.climb, 1.0, None).into_iter(), &mut rough);
                z -= sd;
                continue;
            }
            raster(r, m, along_x, sample, &inside_clip, rt, op.rough_stepover, &mut rough, op.allowance, z.max(-r.depth), true, None, span);
            z -= sd;
        }
        if to_floor {
            let mut stock = Stock::new(r, m, rt, &[], None, sample, span);
            rough_layers(op, rt, sd, r, m, sample, &inside_clip, &mut stock, span, &mut rough);
        }
        if !rough.moves.is_empty() {
            res.paths.push(rough);
        }
        for (n, &(index, t)) in more.iter().enumerate() {
            let before: Vec<Earlier> = std::iter::once(rt).chain(more[..n].iter().map(|b| b.1)).map(|t| Earlier { tool: t.clone(), boundary: area.clone() }).collect();
            let mask = RestMask::after(r, m, t, &before, Some(op.allowance));
            let span = if op.relief_area == 2 && !picked { board } else { box_for(t.cut_diameter() / 2.0) };
            let done: Vec<(&Toolpath, &Tool)> = res.paths.iter().map(|p| (p, if p.tool == op.clear_tool { rt } else { more.iter().find(|b| b.0 == p.tool).map_or(rt, |b| b.1) })).collect();
            let mut stock = Stock::new(r, m, t, &done, None, sample, span);
            let mut tp = Toolpath { name: format!("{} [rough {}]", op.name, n + 2), tool: index, feed_xy: t.feed_xy, feed_z: t.feed_z, moves: Vec::new(), comp: 0, plug: false, from_above: false, planned: false };
            let sd = crate::cam::step_down(op.clear_down.get(n).copied().unwrap_or(0.0), t);
            rough_layers(op, t, sd, r, m, sample, &|x, y| mask.at(x, y) > 0 && inside_clip(x, y), &mut stock, span, &mut tp);
            if !tp.moves.is_empty() {
                res.paths.push(tp);
            }
        }
    }
    let mut fin = Toolpath { name: op.name.clone(), tool: -1, feed_xy: finish_tool.feed_xy, feed_z: finish_tool.feed_z, moves: Vec::new(), comp: 0, plug: false, from_above: false, planned: false };
    let rest = rest.filter(|_| !op.waterline);
    let mask = rest.filter(|e| !e.is_empty()).map(|e| RestMask::new(r, m, finish_tool, e));
    if op.finish_down > 0.0 {
        // The steps down, only where the finishing pass would meet more than the limit. Each step is cut in laps, `wide`
        // apart, then rows as narrow as the finishing's go where those left more than `ridge` standing. So nowhere is there ever more
        // than a step and a ridge over the bit, which together are the limit.
        let down = op.finish_down.max(r.depth / 200.0);
        if down > op.finish_down + 1e-9 {
            res.warnings.push(format!("{}: the finishing depth per pass is very small for this model; at most 200 steps down are cut", op.name));
        }
        // what is measured against the limit has the grid's own fault in it: up to 4 % in slots the bit only just fits in
        let down = 0.95 * down;
        let ridge = 0.1 * down;
        let half = finish_tool.cut_diameter() / 2.0;
        let wide = (match finish_tool.kind {
            ToolType::BallNose | ToolType::TaperedBall => (2.0 * half * ridge.min(half) - ridge.min(half).powi(2)).max(0.0).sqrt(),
            ToolType::VBit => ridge * (finish_tool.angle / 2.0 * PI / 180.0).tan(),
            _ => half,
        } / half.max(1e-6)).min(0.5).max(op.stepover);
        let done: Vec<(&Toolpath, &Tool)> = res.paths.iter().map(|p| (p, more.iter().find(|b| b.0 == p.tool && p.tool != op.clear_tool).map_or(rough_tool.unwrap_or(finish_tool), |b| b.1))).collect();
        let mut stock = Stock::new(r, m, finish_tool, &done, mask.as_ref(), sample, span);
        let tips = Tips::new(r, m, finish_tool, 0.0, sample, span, &inside_clip);
        let mut z = 0.0;
        while z - (down - ridge) > -r.depth + 1e-4 && !crate::cam::stopped() {
            z -= down - ridge;
            // laps round what stands, along the walls; then rows; before the finishing itself once more where a place had
            // to be left higher (the next step finds the others)
            let last = z - (down - ridge) <= -r.depth + 1e-4;
            for round in 0..if last { 5 } else { 2 } {
                let lap = round == 0;
                let over = if lap { 1e-4 } else { ridge };
                stock.look(z + over);
                let from = fin.moves.len();
                let need = |x: f64, y: f64| {
                    let top = if lap { stock.at(x, y) } else { stock.near(x, y) };
                    top > z + over && inside_clip(x, y) && mask.as_ref().is_none_or(|k| k.at(x, y) > 0) && top - tip_up_to(r, finish_tool, x, y, 0.0, (top - down + 1e-9).min(0.0)) > down
                };
                if let (true, Some(tips)) = (lap, &tips) {
                    let step = 0.002_f64.max(wide * finish_tool.cut_diameter());
                    let way = Way { r, t: finish_tool, inside_clip: &need, sample, allowance: 0.0, floor: z, reach: step * 1.5 + 2.0 * finish_tool.cut_diameter(), rise: ROUGH_RISE, stock: Some((&stock, down)) };
                    cut_laps(&way, m, tips.laps(z, step, op.climb, 0.3, Some(&need)).into_iter(), &mut fin);
                } else if !lap {
                    raster_from(r, m, along_x, sample, &need, finish_tool, op.stepover, &mut fin, 0.0, z, true, None, span, 1, Some((&stock, down)));
                }
                if !lap && fin.moves.len() == from {
                    break;
                }
                stock.cut(&fin.moves[from..], finish_tool);
            }
        }
    }
    match rest {
        Some([]) => {
            res.warnings.push(format!("{}: rest machining needs an earlier 3D toolpath on this model; cutting everything", op.name));
            raster(r, m, along_x, sample, &inside_clip, finish_tool, op.stepover, &mut fin, 0.0, 0.0, false, None, span);
        }
        Some(_) => {
            let mask = mask.expect("made above");
            // patch by patch, the nearest next
            let mut left: Vec<usize> = (0..mask.boxes.len()).collect();
            let mut here = pt(0.0, 0.0);
            let mid = |b: &Rect| pt((b.x0 + b.x1) / 2.0, (b.y0 + b.y1) / 2.0);
            while !left.is_empty() {
                let k = (0..left.len()).min_by(|&a, &b| dist(here, mid(&mask.boxes[left[a]])).total_cmp(&dist(here, mid(&mask.boxes[left[b]])))).unwrap();
                let id = left.swap_remove(k);
                let b = mask.boxes[id];
                raster(r, m, mask.along_x[id], sample, &|x, y| clip.inside(x, y) && mask.at(x, y) == id as u32 + 1, finish_tool, op.stepover, &mut fin, 0.0, 0.0, false, Some(b), span);
                here = mid(&b);
            }
        }
        None if op.waterline => crate::waterline::waterline(r, m, finish_tool, op.stepover, op.steep_angle, &inside_clip, &mut fin),
        None if op.relief_way == 2 => {
            let region = if area.is_empty() { vec![rect_contour(span.x0.max(0.0), span.y0.max(0.0), span.x1.min(m.w), span.y1.min(m.h))] } else { area.clone() };
            let way = Way { r, t: finish_tool, inside_clip: &inside_clip, sample, allowance: 0.0, floor: f64::MIN, reach: 2.0 * finish_tool.cut_diameter(), rise: finish_tool.cut_diameter(), stock: None };
            laps(&way, m, &region, op.stepover, &mut fin);
        }
        None => {
            raster(r, m, along_x, sample, &inside_clip, finish_tool, op.stepover, &mut fin, 0.0, 0.0, false, None, span);
            if op.relief_way == 1 {
                // and across: rows both ways leave no ridges along either axis
                raster(r, m, !along_x, sample, &inside_clip, finish_tool, op.stepover, &mut fin, 0.0, 0.0, false, None, span);
            }
        }
    }
    res.paths.push(fin);
    res.paths.iter_mut().for_each(|p| p.from_above = true);
    res
}

/// The roughing layers of one bit, a pass depth apart, the last one at the allowance over the model's lowest point.
/// Only where a layer still finds wood (`stock`), and never more than a pass depth of it at once.
#[allow(clippy::too_many_arguments)]
fn rough_layers(op: &Op, t: &Tool, sd: f64, r: &Relief, m: &Material, sample: f64, clip: &dyn Fn(f64, f64) -> bool, stock: &mut Stock, span: Rect, tp: &mut Toolpath) {
    let step = 0.002_f64.max(clampf(op.rough_stepover, 0.02, 0.5) * t.cut_diameter());
    let tips = (op.rough_way == 1).then(|| Tips::new(r, m, t, op.allowance, sample, span, clip)).flatten();
    let last = -(r.depth - op.allowance.max(0.0)) + 0.001; // a hair over it: a layer only cuts where the bit can go lower
    let mut z = 0.0_f64;
    while z > last && !crate::cam::stopped() {
        z = if z - sd < last + 0.002 { last } else { z - sd };
        stock.look(z + STOCK_TOL);
        let from = tp.moves.len();
        let need = |x: f64, y: f64| stock.at(x, y) > z + STOCK_TOL && clip(x, y);
        let guard = Some((&*stock, sd + 1e-6));
        match &tips {
            Some(tips) => {
                let way = Way { r, t, inside_clip: clip, sample, allowance: op.allowance, floor: z, reach: step * 1.5 + 2.0 * t.cut_diameter(), rise: ROUGH_RISE, stock: guard };
                cut_laps(&way, m, tips.laps(z, step, op.climb, 1.0, Some(&need)).into_iter(), tp);
            }
            None => raster_from(r, m, op.raster_angle % 180 == 0, sample, &need, t, op.rough_stepover, tp, op.allowance, z, true, None, span, 1, guard),
        }
        stock.cut(&tp.moves[from..], t);
    }
}

/// Project toolpath onto a 3D model: every cutting move (below the surface) is cut into short steps whose depth is
/// measured down from the model's surface there instead of from the flat board top; rapids and lifts stay as they are.
pub fn project_paths(paths: &mut [crate::job::Toolpath], r: &Relief) {
    use crate::job::{Move, MoveType};
    const STEP: f64 = 0.02;
    for tp in paths {
        let (mut x, mut y, mut z) = (0.0, 0.0, f64::MAX);
        let mut out = Vec::with_capacity(tp.moves.len() * 2);
        for m in &tp.moves {
            if crate::cam::too_many(out.len()) {
                break;
            }
            let (nx, ny, nz) = (m.x.unwrap_or(x), m.y.unwrap_or(y), m.z.unwrap_or(z));
            let cutting = m.kind == MoveType::Linear && (nz < 0.0 || z < 0.0) && z != f64::MAX;
            if cutting {
                let n = ((nx - x).hypot(ny - y) / STEP).ceil().max(1.0) as usize;
                for k in 1..=n {
                    let f = k as f64 / n as f64;
                    let (px, py, pz) = (x + (nx - x) * f, y + (ny - y) * f, z + (nz - z) * f);
                    let dz = if pz < 0.0 { r.surface_at(px, py) } else { 0.0 };
                    out.push(Move::linear(Some(px), Some(py), Some(pz + dz)));
                }
            } else {
                out.push(*m);
            }
            (x, y, z) = (nx, ny, nz);
        }
        tp.moves = out;
    }
}

/// Height field from the relief's picture: brightness is height (white = the board's surface, black = `depth` down),
/// or the other way round for a lithophane (`pic_invert`). Auto levels stretch the picture's own range over the whole
/// depth; smoothing is a box blur of `pic_smooth` pixels. The grid is the picture's own pixels (rows flipped: y is up).
/// A picture that doesn't decode leaves the height empty ("file missing" in the dialog).
pub fn rasterize_picture(r: &mut Relief) {
    r.height.clear();
    (r.nx, r.ny) = (0, 0);
    let Some(g) = crate::photo::Gray::from_op(r.pic_w, r.pic_h, &r.pic).filter(|g| g.w >= 2 && g.h >= 2 && g.w.max(g.h) <= 4000) else { return };
    let (lo, hi) = if r.pic_levels {
        let (dark_lo, dark_hi) = g.levels(); // darkness range; brightness is its mirror
        (1.0 - dark_hi, 1.0 - dark_lo)
    } else {
        (0.0, 1.0)
    };
    let mut v: Vec<f32> = g.px.iter().map(|&p| (((f64::from(p) / 255.0 - lo) / (hi - lo).max(1e-6)).clamp(0.0, 1.0)) as f32).collect();
    // box blur, rows then columns (clamped edges)
    v = box_blur(&v, g.w, g.h, r.pic_smooth.min(20) as usize);
    if r.pic_invert {
        v.iter_mut().for_each(|x| *x = 1.0 - *x);
    }
    r.nx = g.w as i32;
    r.ny = g.h as i32;
    r.height = (0..g.h).rev().flat_map(|row| v[row * g.w..(row + 1) * g.w].to_vec()).collect(); // row 0 of the picture = top = highest y
}

/// Box blur of a `w` × `h` grid, `k` cells each way, rows then columns (edges clamped); `k` 0 = a copy.
fn box_blur(v: &[f32], w: usize, h: usize, k: usize) -> Vec<f32> {
    if k == 0 {
        return v.to_vec();
    }
    let pass = |src: &[f32], horizontal: bool| -> Vec<f32> {
        let mut out = vec![0.0; src.len()];
        let (len, lines) = if horizontal { (w, h) } else { (h, w) };
        for line in 0..lines {
            let at = |i: usize| if horizontal { src[line * w + i] } else { src[i * w + line] };
            for i in 0..len {
                let (a, b) = (i.saturating_sub(k), (i + k).min(len - 1));
                let val = (a..=b).map(at).sum::<f32>() / (b - a + 1) as f32;
                if horizontal { out[line * w + i] = val } else { out[i * w + line] = val }
            }
        }
        out
    };
    pass(&pass(v, true), false)
}

// ---- shapes raised from vectors ---------------------------------------------------------------------------------

/// `Relief::shape` names, in order (0 = not a shape)
pub const SHAPES: [&str; 4] = ["", "round", "angled", "flat"];
/// longest side of a shape's height map, cells
const SHAPE_CELLS: usize = 500;

/// The box a shape's outlines take, one cell wider all round (the rim outside the outline is the base).
pub fn shape_box(src: &[Contour]) -> Option<Rect> {
    let mut b = Rect::default();
    let mut any = false;
    for c in src.iter().filter(|c| c.closed) {
        for p in crate::geom::flatten(c, crate::geom::FLATTEN_TOL) {
            b.add(p);
            any = true;
        }
    }
    let pad = b.w().max(b.h()) / SHAPE_CELLS as f64;
    (any && b.w() > 1e-6 && b.h() > 1e-6).then_some(Rect { x0: b.x0 - pad, y0: b.y0 - pad, x1: b.x1 + pad, y1: b.y1 + pad })
}

/// Squared distance, in cells, from every cell to the nearest cell that is not `inside` (Felzenszwalb and
/// Huttenlocher's two-pass transform: exact, linear in the number of cells). Every column and row must hold an
/// outside cell (`shape_box` leaves a rim), or that line keeps the stand-in "far" value.
fn dist2_to_outside(inside: &[bool], w: usize, h: usize) -> Vec<f64> {
    const FAR: f64 = 1e15; // f64: ulp 0.125 here, so q² still counts against it
    // lower envelope of the parabolas (q - i)² + f[i] along one line
    let pass = |f: &[f64], out: &mut [f64]| {
        let n = f.len();
        let (mut v, mut z) = (vec![0usize; n], vec![0f64; n + 1]);
        let mut k = 0usize;
        (z[0], z[1]) = (f64::NEG_INFINITY, f64::INFINITY);
        for q in 1..n {
            let cross = |p: usize| ((f[q] + (q * q) as f64) - (f[p] + (p * p) as f64)) / (2.0 * (q as f64 - p as f64));
            let mut s = cross(v[k]);
            while s <= z[k] {
                k -= 1; // z[0] is -inf, so k never goes below 0
                s = cross(v[k]);
            }
            k += 1;
            v[k] = q;
            z[k] = s;
            z[k + 1] = f64::INFINITY;
        }
        k = 0;
        for (q, o) in out.iter_mut().enumerate() {
            while z[k + 1] < q as f64 {
                k += 1;
            }
            *o = (q as f64 - v[k] as f64).powi(2) + f[v[k]];
        }
    };
    let mut g: Vec<f64> = inside.iter().map(|&i| if i { FAR } else { 0.0 }).collect();
    let (mut col, mut out) = (vec![0f64; h], vec![0f64; h]);
    for x in 0..w {
        for y in 0..h {
            col[y] = g[y * w + x];
        }
        pass(&col, &mut out);
        for y in 0..h {
            g[y * w + x] = out[y];
        }
    }
    let mut row = vec![0f64; w];
    for y in 0..h {
        pass(&g[y * w..(y + 1) * w], &mut row);
        g[y * w..(y + 1) * w].copy_from_slice(&row);
    }
    g
}

/// Height field of a shape raised from its outlines (`Relief::shape_src`, even-odd), over `shape_box`:
/// - round: an arc that leaves the outline at `shape_angle` and is level where the shape is widest, `depth` tall
/// - angled: straight up at `shape_angle` from the outline, flat once it is `depth` tall
/// - flat: `depth` everywhere inside
///
/// The placement (x, y, w, h) is not touched: moving or stretching the component moves or stretches the shape.
/// ponytail: the round profile is measured against the widest part of the whole shape, so thin strokes of a letter
/// stay low; a profile per local width (the medial axis) is the upgrade if letters should all dome alike.
pub fn rasterize_shape(r: &mut Relief) {
    r.height.clear();
    (r.nx, r.ny) = (0, 0);
    let Some(b) = shape_box(&r.shape_src).filter(|_| r.shape != 0) else { return };
    let cell = b.w().max(b.h()) / SHAPE_CELLS as f64;
    let (w, h) = (((b.w() / cell).round() as usize).max(2), ((b.h() / cell).round() as usize).max(2));
    // even-odd scanline fill at the cell centres
    let polys: Vec<Vec<Pt>> = r.shape_src.iter().filter(|c| c.closed).map(|c| crate::geom::flatten(c, cell / 4.0)).collect();
    let mut inside = vec![false; w * h];
    let mut xs: Vec<f64> = Vec::new();
    for iy in 0..h {
        let y = b.y0 + (iy as f64 + 0.5) * b.h() / h as f64;
        xs.clear();
        for poly in &polys {
            for i in 0..poly.len() {
                let (p, q) = (poly[i], poly[(i + 1) % poly.len()]);
                if (p.y > y) != (q.y > y) {
                    xs.push(p.x + (y - p.y) / (q.y - p.y) * (q.x - p.x));
                }
            }
        }
        xs.sort_by(f64::total_cmp);
        for pair in xs.as_chunks::<2>().0 {
            let at = |x: f64| ((x - b.x0) / b.w() * w as f64 - 0.5).ceil().clamp(0.0, w as f64) as usize;
            for ix in at(pair[0])..at(pair[1]) {
                inside[iy * w + ix] = true;
            }
        }
    }
    // distance from the outline, inches (a cell centre next to the outline is half a cell in)
    let cw = b.w() / w as f64;
    let dist: Vec<f64> = dist2_to_outside(&inside, w, h).iter().map(|&d2| (d2.sqrt() - 0.5).max(0.0) * cw).collect();
    let widest = dist.iter().copied().fold(0.0, f64::max);
    if widest <= 0.0 {
        return;
    }
    let a = r.shape_angle.clamp(1.0, 89.0).to_radians();
    let depth = r.depth.max(1e-6);
    r.height = dist
        .iter()
        .zip(&inside)
        .map(|(&d, &on)| {
            let v = if !on {
                0.0
            } else {
                match r.shape {
                    1 => {
                        // arc of radius R through the outline at angle a, level at the widest point
                        let rad = widest / a.sin();
                        let top = rad * (1.0 - a.cos());
                        ((rad * rad - (widest - d).powi(2)).max(0.0).sqrt() - rad * a.cos()) / top
                    }
                    2 => (d * a.tan() / depth).min(1.0),
                    _ => 1.0,
                }
            };
            v.clamp(0.0, 1.0) as f32
        })
        .collect();
    (r.nx, r.ny) = (w as i32, h as i32);
}

#[cfg(test)]
mod tip_tests {
    use super::*;

    /// every cell under the cutter, nothing left out: what `tip_height` must give
    fn plain(r: &Relief, t: &Tool, x: f64, y: f64, allowance: f64) -> f64 {
        let rad = t.reach(r.depth + allowance.abs() + 0.01);
        let (cw, ch) = (r.w / r.nx as f64, r.h / r.ny as f64);
        let k = |v: f64, o: f64, c: f64| (((v - rad - o) / c).floor() as i32, ((v + rad - o) / c).ceil() as i32);
        let ((ix0, ix1), (iy0, iy1)) = (k(x, r.x, cw), k(y, r.y, ch));
        let mut tip = r.surface_at(x, y) + allowance;
        for (ix, iy) in (iy0..=iy1).flat_map(|iy| (ix0..=ix1).map(move |ix| (ix, iy))) {
            let d = (r.x + (ix as f64 + 0.5) * cw - x).hypot(r.y + (iy as f64 + 0.5) * ch - y);
            if d <= rad {
                let s = if ix < 0 || iy < 0 || ix >= r.nx || iy >= r.ny { r.outside() } else { -r.depth * (1.0 - r.at(ix, iy) as f64) };
                let drop = match t.kind {
                    ToolType::BallNose | ToolType::TaperedBall => t.ball_rise(d),
                    ToolType::VBit => d / (t.angle / 2.0 * PI / 180.0).tan(),
                    _ => 0.0,
                };
                tip = tip.max(s + allowance - drop);
            }
        }
        tip.min(0.0)
    }

    #[test]
    fn the_quick_tip_height_is_the_plain_one_to_the_last_bit() {
        let mut seed = 0x9e37_79b9_u64;
        let mut rnd = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed >> 11) as f64 / (1u64 << 53) as f64
        };
        let kinds = [ToolType::EndMill, ToolType::BallNose, ToolType::VBit, ToolType::TaperedBall];
        for round in 0..160 {
            let (nx, ny) = (5 + (rnd() * 60.0) as i32, 5 + (rnd() * 60.0) as i32);
            // smooth hills, steps, noise and flat ground
            let height = (0..nx * ny).map(|i| {
                let (x, y) = ((i % nx) as f64, (i / nx) as f64);
                (match round / 4 % 4 {
                    0 => 0.5 + 0.5 * (x * 0.2).sin() * (y * 0.3).cos(),
                    1 => f64::from((i % nx / 6 + i / nx / 5) % 2),
                    2 => rnd(),
                    _ => 0.5,
                }) as f32
            }).collect();
            let r = Relief { x: 0.3, y: 0.2, w: 1.0 + rnd(), h: 1.0 + rnd(), depth: 0.1 + rnd(), nx, ny, height, free: round % 3 == 0, ..Default::default() };
            let t = Tool { kind: kinds[round % 4], diameter: 0.06 + 0.5 * rnd(), angle: if round % 4 == 3 { 5.0 } else { 20.0 + 100.0 * rnd() }, radius: if round % 4 == 3 { 0.03 } else { 0.0 }, ..Default::default() };
            let allowance = [0.0, 0.02, -0.02][round % 3];
            for _ in 0..150 {
                let (x, y) = (rnd() * 2.8 - 0.2, rnd() * 2.6 - 0.2);
                let (quick, all) = (tip_height(&r, &t, x, y, allowance), plain(&r, &t, x, y, allowance));
                assert_eq!(quick, all, "round {round}, {:?} at {x} {y}", t.kind);
                // asked only whether it stays below a height, the answer is right too
                let limit = -r.depth * rnd();
                assert_eq!(tip_up_to(&r, &t, x, y, allowance, limit) < limit, all < limit, "round {round}, {:?} at {x} {y} below {limit}", t.kind);
            }
        }
    }
}

#[cfg(test)]
mod shape_tests {
    use super::*;
    use crate::geom::{pt, Node};

    fn ring(pts: &[(f64, f64)]) -> Contour {
        Contour { nodes: pts.iter().map(|&(x, y)| Node::at(pt(x, y))).collect(), closed: true }
    }
    fn circle(cx: f64, cy: f64, rad: f64) -> Contour {
        ring(&(0..180).map(|i| (cx + rad * (i as f64 * 2.0).to_radians().cos(), cy + rad * (i as f64 * 2.0).to_radians().sin())).collect::<Vec<_>>())
    }
    fn shape(kind: u8, angle: f64, depth: f64, src: Vec<Contour>) -> Relief {
        let mut r = Relief { shape: kind, shape_angle: angle, depth, shape_src: src, ..Default::default() };
        let b = shape_box(&r.shape_src).unwrap();
        (r.x, r.y, r.w, r.h) = (b.x0, b.y0, b.w(), b.h());
        rasterize_shape(&mut r);
        r
    }
    /// height above the base, inches, at a board point
    fn up(r: &Relief, x: f64, y: f64) -> f64 {
        r.depth + r.surface_at(x, y)
    }

    #[test]
    fn a_dome_is_full_height_in_the_middle_and_at_the_base_on_its_outline() {
        let r = shape(1, 90.0, 0.5, vec![circle(3.0, 3.0, 2.0)]);
        assert!((up(&r, 3.0, 3.0) - 0.5).abs() < 0.01, "top {}", up(&r, 3.0, 3.0));
        assert!(up(&r, 4.98, 3.0) < 0.1 && up(&r, 5.006, 3.0) < 1e-6, "edge {}", up(&r, 4.98, 3.0)); // 5.006: in the base rim
        // a 90 degree dome over a circle is half an ellipsoid: at half the radius, sqrt(1 - 0.25) of the height
        assert!((up(&r, 4.0, 3.0) - 0.5 * 0.75f64.sqrt()).abs() < 0.012, "half way {}", up(&r, 4.0, 3.0));
        // a shallower start angle makes a flatter cap: lower half way out
        let low = shape(1, 30.0, 0.5, vec![circle(3.0, 3.0, 2.0)]);
        assert!(up(&low, 4.5, 3.0) < up(&r, 4.5, 3.0) - 0.05);
    }

    #[test]
    fn an_angled_shape_rises_at_its_angle_and_goes_flat_at_its_height() {
        let sq = ring(&[(0.0, 0.0), (4.0, 0.0), (4.0, 4.0), (0.0, 4.0)]);
        let r = shape(2, 45.0, 0.5, vec![sq.clone()]);
        assert!((up(&r, 0.25, 2.0) - 0.25).abs() < 0.02, "45 degrees: as high as far in, {}", up(&r, 0.25, 2.0));
        assert!((up(&r, 2.0, 2.0) - 0.5).abs() < 1e-6 && (up(&r, 1.0, 2.0) - 0.5).abs() < 1e-6, "flat top");
        // a hole (an outline inside another) stays at the base, and the shape slopes down to it too
        let holed = shape(2, 45.0, 0.5, vec![sq.clone(), circle(2.0, 2.0, 0.8)]);
        assert!(up(&holed, 2.0, 2.0) < 1e-6, "the hole is not raised");
        assert!((up(&holed, 2.0, 3.0) - 0.2).abs() < 0.03, "0.2 in from the hole's edge: {}", up(&holed, 2.0, 3.0));
        // flat: a plateau
        let flat = shape(3, 45.0, 0.3, vec![sq]);
        assert!((up(&flat, 0.1, 0.1) - 0.3).abs() < 1e-6 && up(&flat, -0.005, 2.0) < 1e-6);
    }

    /// a look: `GCARVE_SHAPE_OUT=x.tlp cargo test -p gcarve-core --lib shape_sample -- --ignored`, then open it
    #[test]
    #[ignore]
    fn shape_sample() {
        let Ok(out) = std::env::var("GCARVE_SHAPE_OUT") else { return };
        let mut d = crate::document::Document::default();
        (d.material.w, d.material.h, d.material.t) = (18.0, 8.0, 0.75);
        d.sheets = vec![d.material.clone()];
        let star = ring(&(0..12).map(|i| { let a = (i as f64 * 30.0 + 90.0).to_radians(); let r = if i % 2 == 0 { 2.6 } else { 1.2 }; (4.0 + r * a.cos(), 4.0 + r * a.sin()) }).collect::<Vec<_>>());
        let sq = ring(&[(12.0, 1.5), (17.0, 1.5), (17.0, 6.5), (12.0, 6.5)]);
        for (i, (kind, angle, depth, src)) in [(1u8, 60.0, 0.4, vec![star]), (1, 90.0, 0.4, vec![circle(9.0, 4.0, 2.2)]), (2, 35.0, 0.3, vec![sq, circle(14.5, 4.0, 1.2)])].into_iter().enumerate() {
            let mut r = shape(kind, angle, depth, src);
            r.id = i as i32 + 1;
            r.name = format!("Shape {}", i + 1);
            d.reliefs.push(r);
        }
        d.next_relief_id = 4;
        std::fs::write(out, crate::project::save_project(&d)).unwrap();
    }

    #[test]
    fn a_shape_comes_back_from_a_saved_project_the_same() {
        let mut d = crate::document::Document::default();
        let mut r = shape(2, 30.0, 0.4, vec![ring(&[(1.0, 1.0), (5.0, 1.0), (5.0, 3.0), (1.0, 3.0)])]);
        r.id = 1;
        d.reliefs.push(r.clone());
        let back = crate::project::load_project(&crate::project::save_project(&d)).expect("loads").reliefs.remove(0);
        assert_eq!((back.shape, back.shape_angle, back.shape_src.len()), (2, 30.0, 1));
        assert_eq!((back.nx, back.ny), (r.nx, r.ny));
        assert!(back.height.iter().zip(&r.height).all(|(a, b)| (a - b).abs() < 1e-6), "the height is rebuilt the same");
    }
}

// ---- 3D components ---------------------------------------------------------------------------------------------

/// `Op::relief` value for a 3D toolpath that cuts every component combined.
pub const ALL_MODELS: i32 = 0;

/// A height map as text for the project: 16-bit heights, zlib, base64.
pub fn pack_heights(h: &[f32]) -> String {
    let raw: Vec<u8> = h.iter().flat_map(|&v| ((v.clamp(0.0, 1.0) * 65535.0).round() as u16).to_le_bytes()).collect();
    crate::photo::b64_encode(&miniz_oxide::deflate::compress_to_vec_zlib(&raw, 6))
}
/// `pack_heights` back; empty when the text is damaged or not `n` values long.
pub fn unpack_heights(text: &str, n: usize) -> Vec<f32> {
    let Ok(raw) = miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(&crate::photo::b64_decode(text), 2 * n) else { return Vec::new() };
    if raw.len() != 2 * n {
        return Vec::new();
    }
    raw.as_chunks::<2>().0.iter().map(|b| f32::from(u16::from_le_bytes(*b)) / 65535.0).collect()
}

/// The component's own heights (0..1) after smoothing and the slice.
fn shaped(r: &Relief) -> Vec<f32> {
    let mut v = box_blur(&r.height, r.nx as usize, r.ny as usize, r.smooth.min(50) as usize);
    let (lo, hi) = (r.clip_lo.clamp(0.0, 1.0) as f32, r.clip_hi.clamp(0.0, 1.0) as f32);
    if lo > 0.0 || hi < 1.0 {
        let span = (hi - lo).max(1e-4);
        v.iter_mut().for_each(|x| *x = ((x.clamp(lo, hi.max(lo)) - lo) / span).clamp(0.0, 1.0));
    }
    v
}

fn plain(r: &Relief) -> bool {
    r.combine == 0 && r.lift == 0.0 && r.clip_lo <= 0.0 && r.clip_hi >= 1.0 && r.smooth == 0
}

/// The components combined, in order, into one model over their joint box: each adds its height (lift + depth ×
/// shape) where it lies, subtracts it, or keeps the higher / lower of it and what is there; the board between them is
/// the base (0). The result is an ordinary relief whose top touches the board surface, so everything that cuts or
/// follows a relief takes it. None when nothing stands out.
pub fn composite(parts: &[&Relief]) -> Option<Relief> {
    let parts: Vec<&Relief> = parts.iter().copied().filter(|r| r.nx >= 2 && r.ny >= 2 && r.height.len() == (r.nx * r.ny) as usize).collect();
    match parts.as_slice() {
        [] => return None,
        [r] if plain(r) => return Some((*r).clone()),
        _ => {}
    }
    let (x0, y0) = parts.iter().fold((f64::MAX, f64::MAX), |a, r| (a.0.min(r.x), a.1.min(r.y)));
    let (x1, y1) = parts.iter().fold((f64::MIN, f64::MIN), |a, r| (a.0.max(r.x + r.w), a.1.max(r.y + r.h)));
    let (w, h) = (x1 - x0, y1 - y0);
    // the finest component's cells, at most about 1.5 M cells (4000 a side: drawn as a texture)
    let cell = parts.iter().map(|r| (r.w / r.nx as f64).min(r.h / r.ny as f64)).fold(f64::MAX, f64::min).max((w * h / 1.5e6).sqrt());
    let nx = ((w / cell).ceil() as i32).clamp(2, 4000);
    let ny = ((h / cell).ceil() as i32).clamp(2, 4000);
    let (cw, ch) = (w / nx as f64, h / ny as f64);
    let mut c = vec![0.0f64; (nx * ny) as usize];
    for r in &parts {
        let v = shaped(r);
        // only the cells whose centre lies on this component
        let (ix0, ix1) = (((r.x - x0) / cw - 0.5).ceil().max(0.0) as i32, (((r.x + r.w - x0) / cw - 0.5).floor() as i32).min(nx - 1));
        let (iy0, iy1) = (((r.y - y0) / ch - 0.5).ceil().max(0.0) as i32, (((r.y + r.h - y0) / ch - 0.5).floor() as i32).min(ny - 1));
        for iy in iy0..=iy1 {
            let py = y0 + (iy as f64 + 0.5) * ch;
            let jy = (((py - r.y) / r.h * r.ny as f64) as i32).clamp(0, r.ny - 1);
            for ix in ix0..=ix1 {
                let px = x0 + (ix as f64 + 0.5) * cw;
                let jx = (((px - r.x) / r.w * r.nx as f64) as i32).clamp(0, r.nx - 1);
                let hv = r.lift + r.depth * f64::from(v[(jy * r.nx + jx) as usize]);
                let cur = &mut c[(iy * nx + ix) as usize];
                *cur = match r.combine {
                    0 => *cur + hv,
                    1 => *cur - hv,
                    2 => cur.max(hv),
                    _ => cur.min(hv),
                };
            }
        }
    }
    // the base is the board's level (0) wherever components cover the whole box
    let (lo, top) = c.iter().fold((0.0f64, f64::MIN), |a, &v| (a.0.min(v), a.1.max(v)));
    if top - lo < 1e-6 {
        return None;
    }
    let name = parts.iter().map(|r| r.name.as_str()).collect::<Vec<_>>().join(" + ");
    Some(Relief {
        id: ALL_MODELS,
        name,
        x: x0,
        y: y0,
        w,
        h,
        depth: top - lo,
        nx,
        ny,
        height: c.iter().map(|&v| ((v - lo) / (top - lo)) as f32).collect(),
        free: parts.iter().any(|r| r.free),
        ..Default::default()
    })
}

/// What a 3D toolpath (or a toolpath that follows a model) cuts: one component with its settings, or with
/// `ALL_MODELS` every component combined.
pub fn model_for(doc: &crate::document::Document, id: i32) -> Option<Relief> {
    composite(&doc.reliefs.iter().filter(|r| id == ALL_MODELS || r.id == id).collect::<Vec<_>>())
}

/// Closed vectors round where the model stands above its base (VCarve's boundary from components): to cut it out or
/// to keep a 3D toolpath inside it.
pub fn outline(r: &Relief) -> Vec<Contour> {
    let (w, h) = (r.nx as usize, r.ny as usize);
    if w < 2 || h < 2 || r.height.len() != w * h {
        return Vec::new();
    }
    // the tracer reads row 0 as the top: rows flipped; 0 = ink where the model stands
    let gray: Vec<u8> = (0..h).rev().flat_map(|row| r.height[row * w..(row + 1) * w].iter().map(|&v| if v > 0.002 { 0u8 } else { 255 })).collect();
    let o = crate::trace::TraceOptions { threshold: Some(128), width_in: r.w, smooth_px: 0.7, min_area_px: 4.0, ..Default::default() };
    // `a.then(b)` applies b first: stretch rows to the cell height, then move onto the board
    let to_board = crate::geom::Affine::translate(r.x, r.y).then(&crate::geom::Affine::scale(1.0, (r.h / h as f64) / (r.w / w as f64)));
    crate::trace::trace(&gray, w, h, &o).iter().map(|c| crate::geom::transformed(c, &to_board)).collect()
}

#[cfg(test)]
mod obj_tests {
    use super::*;

    /// A Y-up OBJ square pyramid (quad base, triangle sides, slashes and a negative index) comes in Z-up, its tip the
    /// highest point, and carves like the same STL would.
    #[test]
    fn an_obj_model_loads_upright_with_quads_slashes_and_relative_indices() {
        let obj = b"# pyramid\nmtllib x.mtl\nv 0 0 0\nv 2 0 0\nv 2 0 -2\nv 0 0 -2\nv 1 1.5 -1\nvn 0 1 0\nf 1/1/1 2/2/1 3/3/1 4/4/1\nf 1 2 5\nf 2 3 5\nf 3 4 5\nf 4 1 -1\n";
        let tris = load_stl(obj).unwrap();
        assert_eq!(tris.len(), 2 + 4, "the quad base is two triangles");
        let top = tris.iter().flat_map(|t| [t.a, t.b, t.c]).fold(f64::MIN, |m, p| m.max(p.z));
        assert!((top - 1.5).abs() < 1e-9, "Y-up height became Z");
        assert!(tris.iter().flat_map(|t| [t.a, t.b, t.c]).all(|p| (0.0..=2.0).contains(&p.y)), "depth -Z became +Y");
        let mut r = Relief { w: 2.0, h: 2.0, depth: 0.5, ..Default::default() };
        rasterize_relief(&tris, &mut r, 400);
        let peak = r.height.iter().cloned().fold(0.0f32, f32::max);
        assert!(peak > 0.9 && r.at(0, 0) < 0.2, "the tip stands up in the middle");
        assert!(load_stl(b"v 0 0 0\nv 1 0 0\n").is_err() && load_stl(b"v 0 0 x\nf 1 1 1\n").is_err());
    }
    #[test]
    fn binary_stl_with_padding_or_a_wrong_count_still_loads() {
        let mut b = vec![0u8; 80];
        b.extend(9u32.to_le_bytes()); // says 9, holds 2
        for k in 0..2 {
            b.extend([0u8; 12]);
            for v in [0.0f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, k as f32] {
                b.extend(v.to_le_bytes());
            }
            b.extend([0u8; 2]);
        }
        assert_eq!(load_stl(&b).unwrap().len(), 2);
        b[80..84].copy_from_slice(&2u32.to_le_bytes());
        b.extend([0u8; 7]); // padding after the last triangle
        assert_eq!(load_stl(&b).unwrap().len(), 2);
        assert_eq!(load_stl(b"SOLID x\nFACET NORMAL 0 0 1\nVERTEX 0 0 0\nVERTEX 1 0 0\nVERTEX 0 1 0\n").unwrap().len(), 1);
    }

}

#[cfg(test)]
mod free_part_tests {
    use super::*;

    /// Inbox #236: a part whose sides taper down to its lowest point right at the edge of its box. As a relief the board
    /// round the box stays at the top and holds a ball nose up there; cut free, the bit reaches the bottom of the taper.
    #[test]
    fn a_part_cut_free_lets_the_bit_reach_edges_that_taper_to_the_bottom() {
        // a ridge: high in the middle, down to the base at both long edges of the box
        let (nx, ny) = (40, 20);
        let height: Vec<f32> = (0..nx * ny).map(|i| { let iy = i / nx; 1.0 - ((iy as f32 + 0.5) / ny as f32 - 0.5).abs() * 2.0 }).collect();
        let mut r = Relief { x: 1.0, y: 1.0, w: 4.0, h: 2.0, depth: 0.5, nx, ny, height, ..Default::default() };
        let ball = Tool { kind: ToolType::BallNose, diameter: 0.25, ..Default::default() };
        let edge = (3.0, 1.0 + 0.01); // on the taper, right at the box edge: the surface is at the base there
        assert!(r.surface_at(edge.0, edge.1) < -0.45);
        let held = tip_height(&r, &ball, edge.0, edge.1, 0.0);
        assert!(held > -0.2, "as a relief, the board outside holds the bit up ({held:.3})");
        r.free = true;
        let reached = tip_height(&r, &ball, edge.0, edge.1, 0.0);
        assert!(reached < -0.4, "cut free, the bit goes down the taper ({reached:.3})");
        assert_eq!(r.surface_at(0.5, 0.5), -0.5, "and the board round it is cleared to the model's lowest point");
    }

    #[test]
    fn a_model_turns_so_the_chosen_side_faces_up() {
        let t = Triangle { a: Pt3 { x: 0.0, y: 0.0, z: 0.0 }, b: Pt3 { x: 2.0, y: 0.0, z: 0.0 }, c: Pt3 { x: 0.0, y: 0.0, z: 5.0 } };
        let span = |v: &[Triangle]| { let ps: Vec<Pt3> = v.iter().flat_map(|t| [t.a, t.b, t.c]).collect(); let f = |g: fn(&Pt3) -> f64| ps.iter().map(g).fold(f64::MIN, f64::max) - ps.iter().map(g).fold(f64::MAX, f64::min); (f(|p| p.x), f(|p| p.y), f(|p| p.z)) };
        assert_eq!(span(&oriented(&[t], 0, 0)), (2.0, 0.0, 5.0));
        assert_eq!(span(&oriented(&[t], 2, 0)), (5.0, 0.0, 2.0), "+X up: the 2 long side now stands up");
        assert_eq!(span(&oriented(&[t], 2, 1)), (0.0, 5.0, 2.0), "a quarter turn swaps X and Y");
    }
}

#[cfg(test)]
mod strategy_tests {
    use super::*;
    use crate::job::MoveType;

    /// a dome standing in the middle of its box, the base all round it
    fn dome() -> Relief {
        let n = 40;
        let height = (0..n * n).map(|i| { let (x, y) = ((i % n) as f64 / n as f64 - 0.5, (i / n) as f64 / n as f64 - 0.5); (1.0 - (x.hypot(y) / 0.35).powi(2)).max(0.0) as f32 }).collect();
        Relief { x: 2.0, y: 2.0, w: 4.0, h: 4.0, depth: 0.5, nx: n, ny: n, height, ..Default::default() }
    }
    fn run(op: &Op) -> Toolpath {
        let m = Material { w: 12.0, h: 10.0, t: 0.75, ..Default::default() };
        let ball = Tool { kind: ToolType::BallNose, diameter: 0.25, feed_xy: 60.0, feed_z: 20.0, ..Default::default() };
        generate_relief(op, &ball, None, &dome(), &m, None).paths.pop().unwrap()
    }
    fn cuts(tp: &Toolpath) -> Vec<(f64, f64, f64)> {
        let mut at = (0.0, 0.0, 0.0);
        let mut out = Vec::new();
        for mv in &tp.moves {
            at = (mv.x.unwrap_or(at.0), mv.y.unwrap_or(at.1), mv.z.unwrap_or(at.2));
            if mv.kind != MoveType::Rapid {
                out.push(at);
            }
        }
        out
    }
    fn box_of(p: &[(f64, f64, f64)]) -> (f64, f64, f64, f64) {
        p.iter().fold((f64::MAX, f64::MAX, f64::MIN, f64::MIN), |b, q| (b.0.min(q.0), b.1.min(q.1), b.2.max(q.0), b.3.max(q.1)))
    }

    /// Inbox #236 (manual 3D toolpaths, boundary choices): every way and area keeps the bit on or above the surface,
    /// the outline area stays near the dome, the whole board covers the board, and offset laps go round the dome.
    #[test]
    fn rows_both_ways_offset_laps_and_the_three_areas() {
        let base = Op { name: "3D".into(), stepover: 0.2, ..Default::default() };
        let r = dome();
        let ball = Tool { kind: ToolType::BallNose, diameter: 0.25, ..Default::default() };
        for (way, area) in [(0, 0), (1, 0), (2, 0), (0, 1), (2, 1), (0, 2)] {
            let op = Op { relief_way: way, relief_area: area, ..base.clone() };
            let p = cuts(&run(&op));
            assert!(p.len() > 50, "way {way} area {area} cuts");
            for &(x, y, z) in p.iter().step_by(7) {
                assert!(z >= tip_height(&r, &ball, x, y, 0.0) - 0.002, "way {way} area {area}: gouge at {x:.2},{y:.2}");
            }
            let b = box_of(&p);
            match area {
                // the dome's radius is 0.35 × 4 = 1.4 round (4, 4): + the bit radius
                1 => assert!(b.0 > 2.4 && b.2 < 5.6, "outline area stays by the dome: {b:?}"),
                2 => assert!(b.0 < 0.2 && b.2 > 11.8 && b.3 > 9.8, "whole board: {b:?}"),
                _ => assert!(b.0 >= 1.8 && b.2 <= 6.2, "model box + a bit radius: {b:?}"),
            }
        }
        // rows both ways = rows along X plus rows along Y
        let one = cuts(&run(&Op { relief_way: 0, ..base.clone() })).len();
        let both = cuts(&run(&Op { relief_way: 1, ..base.clone() })).len();
        assert!(both > one * 3 / 2, "{both} vs {one}");
        // offset laps: the first lap goes all the way round the area's edge
        let laps = cuts(&run(&Op { relief_way: 2, relief_area: 1, ..base.clone() }));
        let b = box_of(&laps[..laps.len().min(400)]);
        assert!(b.2 - b.0 > 2.5 && b.3 - b.1 > 2.5, "first lap circles the dome: {b:?}");
    }

    #[test]
    fn a_model_lays_flat_on_its_biggest_face_and_turns_freely() {
        // a slab 4 × 2 × 0.2 turned 30° about X and 20° about Y: its big faces no longer face up or down
        let c = |x: f64, y: f64, z: f64| Pt3 { x, y, z };
        let v = [c(0., 0., 0.), c(4., 0., 0.), c(4., 2., 0.), c(0., 2., 0.), c(0., 0., 0.2), c(4., 0., 0.2), c(4., 2., 0.2), c(0., 2., 0.2)];
        let f = [[0, 2, 1], [0, 3, 2], [4, 5, 6], [4, 6, 7], [0, 1, 5], [0, 5, 4], [1, 2, 6], [1, 6, 5], [2, 3, 7], [2, 7, 6], [3, 0, 4], [3, 4, 7]];
        let slab: Vec<Triangle> = f.iter().map(|k| Triangle { a: v[k[0]], b: v[k[1]], c: v[k[2]] }).collect();
        let tilt = Relief { rot: [30.0, 20.0, 0.0], ..Default::default() };
        let tilted = posed(&slab, &tilt);
        let zspan = |t: &[Triangle]| { let z: Vec<f64> = t.iter().flat_map(|q| [q.a.z, q.b.z, q.c.z]).collect(); z.iter().cloned().fold(f64::MIN, f64::max) - z.iter().cloned().fold(f64::MAX, f64::min) };
        assert!(zspan(&tilted) > 0.8, "tilted it stands tall");
        let rot = lay_flat_angles(&tilted).unwrap();
        let flat = posed(&tilted, &Relief { rot, ..Default::default() });
        assert!((zspan(&flat) - 0.2).abs() < 1e-6, "laid flat it is the slab's thickness again: {rot:?} {}", zspan(&flat));
    }
}

#[cfg(test)]
mod component_tests {
    use super::*;

    /// a w × h model whose cells are all `v`
    fn flat(id: i32, x: f64, y: f64, w: f64, h: f64, depth: f64, v: f32) -> Relief {
        Relief { id, name: format!("m{id}"), x, y, w, h, depth, nx: 20, ny: 20, height: vec![v; 400], ..Default::default() }
    }

    #[test]
    fn one_plain_component_is_the_model_itself() {
        let r = flat(1, 1.0, 1.0, 2.0, 2.0, 0.3, 0.5);
        assert_eq!(composite(&[&r]), Some(r.clone()));
    }

    #[test]
    fn components_add_subtract_and_keep_the_higher_in_list_order() {
        // a 0.2 block over the left 2 in, a 0.1 block over the right 2 in, overlapping on x 1..2
        let a = flat(1, 0.0, 0.0, 2.0, 1.0, 0.2, 1.0);
        let mut b = flat(2, 1.0, 0.0, 2.0, 1.0, 0.1, 1.0);
        let z = |m: &Relief, x: f64| m.surface_at(x, 0.5);
        let m = composite(&[&a, &b]).unwrap();
        assert!((m.depth - 0.3).abs() < 1e-6 && (m.x, m.w) == (0.0, 3.0));
        assert!(z(&m, 1.5).abs() < 1e-6 && (z(&m, 0.5) + 0.1).abs() < 1e-6 && (z(&m, 2.5) + 0.2).abs() < 1e-6, "the overlap adds up to the top");
        b.combine = 2;
        let m = composite(&[&a, &b]).unwrap();
        assert!(z(&m, 1.5).abs() < 1e-6 && z(&m, 0.5).abs() < 1e-6 && (z(&m, 2.5) + 0.1).abs() < 1e-6, "the higher one wins where they meet");
        b.combine = 1;
        let m = composite(&[&a, &b]).unwrap();
        // left 0.2, overlap 0.1, right -0.1: top 0.2 at the surface
        assert!((m.depth - 0.3).abs() < 1e-6 && (z(&m, 1.5) + 0.1).abs() < 1e-6 && (z(&m, 2.5) + 0.3).abs() < 1e-6, "subtracted below the base");
        // a lift raises a component's base
        b.combine = 0;
        b.lift = 0.05;
        let m = composite(&[&a, &b]).unwrap();
        assert!((m.depth - 0.35).abs() < 1e-6 && (z(&m, 2.5) + 0.2).abs() < 1e-6);
    }

    #[test]
    fn a_slice_keeps_part_of_the_height_and_smoothing_softens_it() {
        // a ramp from 0 at the left to 1 at the right
        let mut r = Relief { id: 1, x: 0.0, y: 0.0, w: 2.0, h: 1.0, depth: 0.4, nx: 20, ny: 2, height: (0..40).map(|i| (i % 20) as f32 / 19.0).collect(), ..Default::default() };
        r.clip_hi = 0.5; // a flat top over the right half
        let m = composite(&[&r]).unwrap();
        assert!(m.surface_at(1.9, 0.5).abs() < 1e-6 && m.surface_at(1.2, 0.5).abs() < 1e-6 && (m.surface_at(0.02, 0.5) + 0.4).abs() < 1e-6);
        r.clip_hi = 1.0;
        r.clip_lo = 0.5; // the zero plane half way up: the left half is the base
        let m = composite(&[&r]).unwrap();
        assert!((m.surface_at(0.5, 0.5) + 0.4).abs() < 1e-6 && m.surface_at(1.99, 0.5).abs() < 1e-6);
        let step = Relief { id: 2, x: 0.0, y: 0.0, w: 2.0, h: 1.0, depth: 0.4, nx: 20, ny: 2, height: (0..40).map(|i| if i % 20 < 10 { 0.0 } else { 1.0 }).collect(), smooth: 2, ..Default::default() };
        let m = composite(&[&step]).unwrap();
        assert!(m.height.iter().any(|&v| v > 0.1 && v < 0.9), "a soft step");
    }

    #[test]
    fn heights_survive_packing_and_the_outline_hugs_the_model() {
        let r = flat(1, 0.0, 0.0, 1.0, 1.0, 0.2, 0.0);
        let mut h = r.height.clone();
        for iy in 5..15 {
            for ix in 4..12 {
                h[iy * 20 + ix] = 0.7;
            }
        }
        let back = unpack_heights(&pack_heights(&h), h.len());
        assert!(back.iter().zip(&h).all(|(a, b)| (a - b).abs() < 1e-4));
        assert!(unpack_heights("damaged", h.len()).is_empty() && unpack_heights(&pack_heights(&h), 7).is_empty());
        let m = Relief { x: 2.0, y: 1.0, w: 2.0, h: 1.0, height: h, ..r };
        let o = outline(&m);
        assert_eq!(o.len(), 1, "one block, one outline");
        let b = o[0].nodes.iter().fold((f64::MAX, f64::MIN, f64::MAX, f64::MIN), |a, n| (a.0.min(n.p.x), a.1.max(n.p.x), a.2.min(n.p.y), a.3.max(n.p.y)));
        // cells 4..12 of 20 across 2 in from x 2 = 2.4 .. 3.2; rows 5..15 of 20 across 1 in from y 1 = 1.25 .. 1.75
        assert!((b.0 - 2.4).abs() < 0.06 && (b.1 - 3.2).abs() < 0.06 && (b.2 - 1.25).abs() < 0.04 && (b.3 - 1.75).abs() < 0.04, "{b:?}");
    }
}

#[cfg(test)]
mod component_project_tests {
    use super::*;
    use crate::document::{Document, Op, OpType, Tool, ToolType};

    /// Two models saved in a project come back with their heights and settings on any computer (no STL file needed),
    /// and a 3D toolpath on all of them cuts the combined surface.
    #[test]
    fn components_travel_in_the_project_and_cut_combined() {
        let mut d = Document::default();
        let ramp: Vec<f32> = (0..400).map(|i| (i % 20) as f32 / 19.0).collect();
        d.reliefs.push(Relief { id: 1, name: "ramp".into(), source: "/nowhere/ramp.stl".into(), x: 1.0, y: 1.0, w: 4.0, h: 2.0, depth: 0.2, nx: 20, ny: 20, height: ramp, ..Default::default() });
        d.reliefs.push(Relief { id: 2, name: "block".into(), source: "/nowhere/block.stl".into(), x: 4.0, y: 1.0, w: 2.0, h: 2.0, depth: 0.1, nx: 20, ny: 20, height: vec![1.0; 400], combine: 2, lift: 0.05, clip_lo: 0.1, clip_hi: 0.9, smooth: 1, ..Default::default() });
        d.next_relief_id = 3;
        let back = crate::project::load_project(&crate::project::save_project(&d)).unwrap();
        for (a, b) in d.reliefs.iter().zip(&back.reliefs) {
            assert_eq!((a.nx, a.ny, a.combine, a.lift, a.clip_lo, a.clip_hi, a.smooth), (b.nx, b.ny, b.combine, b.lift, b.clip_lo, b.clip_hi, b.smooth));
            assert!(a.height.iter().zip(&b.height).all(|(x, y)| (x - y).abs() < 1e-4) && a.height.len() == b.height.len());
        }
        // plain settings stay out of the file
        let mut p = Document::default();
        p.reliefs.push(Relief { id: 1, nx: 2, ny: 2, height: vec![0.0; 4], ..Default::default() });
        let plain = crate::project::save_project(&p);
        assert!(!plain.contains("\"combine\"") && !plain.contains("\"slice\"") && plain.contains("\"heights\""));

        let mut d = back;
        d.tools.push(Tool { kind: ToolType::BallNose, diameter: 0.125, stepdown: 0.1, feed_xy: 80.0, feed_z: 30.0, ..Default::default() });
        d.ops.push(Op { kind: OpType::Relief, name: "3D".into(), relief: ALL_MODELS, tool: 0, stepover: 0.3, ..Default::default() });
        let g = crate::pipeline::regenerate(&d);
        let xs: Vec<f64> = g.paths[0].iter().flat_map(|p| p.moves.iter()).filter_map(|m| m.x).collect();
        assert!(g.warnings.iter().all(|w| !w.contains("not loaded")), "{:?}", g.warnings);
        let (lo, hi) = xs.iter().fold((f64::MAX, f64::MIN), |a, &x| (a.0.min(x), a.1.max(x)));
        assert!(lo < 1.2 && hi > 5.8, "spans both models: {lo}..{hi}");
    }
}

#[cfg(test)]
mod picture_tests {
    use super::*;
    use crate::photo::b64_encode;

    fn from(px: &[u8], w: u32, h: u32) -> Relief {
        Relief { w: 4.0, h: 2.0, depth: 0.3, pic: b64_encode(px), pic_w: w, pic_h: h, pic_levels: false, pic_smooth: 0, ..Default::default() }
    }

    #[test]
    fn a_picture_becomes_a_height_field_light_high_or_dark_high() {
        // 2 × 2: top row black, white; bottom row grey, white
        let mut r = from(&[0, 255, 128, 255], 2, 2);
        rasterize_picture(&mut r);
        assert_eq!((r.nx, r.ny), (2, 2));
        // y is up: the picture's bottom row comes first
        let g = 128.0 / 255.0;
        assert!((r.at(0, 0) - g).abs() < 1e-6 && r.at(1, 0) == 1.0 && r.at(0, 1) == 0.0 && r.at(1, 1) == 1.0, "{:?}", r.height);
        r.pic_invert = true;
        rasterize_picture(&mut r);
        assert!(r.at(0, 1) == 1.0 && r.at(1, 1) == 0.0 && (r.at(0, 0) - (1.0 - g)).abs() < 1e-6, "{:?}", r.height);
        // a picture that isn't there leaves nothing to cut
        r.pic = "!!".into();
        rasterize_picture(&mut r);
        assert!(r.height.is_empty() && r.nx == 0);
    }

    #[test]
    fn auto_levels_use_the_whole_depth_and_smoothing_softens_steps() {
        // a dull picture (greys 100..160) spreads from 0 to 1
        let px: Vec<u8> = (0..100u32).map(|i| 100 + (i % 10) as u8 * 6).collect();
        let mut r = from(&px, 10, 10);
        r.pic_levels = true;
        rasterize_picture(&mut r);
        let (lo, hi) = r.height.iter().fold((1.0f32, 0.0f32), |(a, b), &x| (a.min(x), b.max(x)));
        assert!(lo < 0.05 && hi > 0.95, "{lo} {hi}");
        // a hard step: smoothing leaves values between, and keeps 0..1
        let step: Vec<u8> = (0..60u32).map(|i| if i % 6 < 3 { 0 } else { 255 }).collect();
        let mut s = from(&step, 6, 10);
        rasterize_picture(&mut s);
        let sharp = s.height.iter().filter(|&&x| x > 0.01 && x < 0.99).count();
        s.pic_smooth = 1;
        rasterize_picture(&mut s);
        let soft = s.height.iter().filter(|&&x| x > 0.01 && x < 0.99).count();
        assert!(sharp == 0 && soft > 10 && s.height.iter().all(|&x| (0.0..=1.0).contains(&x)), "{sharp} {soft}");
    }

    /// The ball-nose finish of a picture relief goes deepest where the picture is dark, and stays above the surface
    /// where it is white: a 3D look at what the picture will carve.
    #[test]
    fn a_picture_relief_cuts_deep_where_it_is_dark() {
        use crate::document::{Material, Op, OpType, Tool, ToolType};
        // left half black, right half white
        let px: Vec<u8> = (0..400).map(|i| if i % 20 < 10 { 0 } else { 255 }).collect();
        let mut r = Relief { id: 1, x: 1.0, y: 1.0, w: 2.0, h: 2.0, depth: 0.3, pic: b64_encode(&px), pic_w: 20, pic_h: 20, pic_levels: false, pic_smooth: 0, ..Default::default() };
        rasterize_picture(&mut r);
        let op = Op { kind: OpType::Relief, name: "R".into(), relief: 1, stepover: 0.2, rough: false, ..Default::default() };
        let tool = Tool { kind: ToolType::BallNose, diameter: 0.125, stepdown: 0.1, feed_xy: 80.0, feed_z: 30.0, ..Default::default() };
        let res = generate_relief(&op, &tool, None, &r, &Material::default(), None);
        let cuts: Vec<(f64, f64)> = res.paths.iter().flat_map(|p| p.moves.iter()).filter_map(|m| Some((m.x?, m.z?))).collect();
        let left = cuts.iter().filter(|(x, _)| *x < 1.8).map(|c| c.1).fold(0.0, f64::min);
        let right = cuts.iter().filter(|(x, _)| *x > 2.2).map(|c| c.1).fold(0.0, f64::min);
        assert!(left < -0.28 && right > -0.02, "dark half deepest {left}, white half {right}");
    }
}

#[cfg(test)]
mod project_tests {
    use super::*;

    #[test]
    fn a_projected_toolpath_rides_the_model_surface() {
        use crate::job::{Move, Toolpath};
        // a flat-topped model 0.5 deep whose right half is all the way down
        let r = Relief { id: 1, x: 0.0, y: 0.0, w: 4.0, h: 2.0, depth: 0.5, nx: 4, ny: 2, height: vec![1.0, 1.0, 0.0, 0.0, 1.0, 1.0, 0.0, 0.0], ..Default::default() };
        let mut tp = vec![Toolpath { moves: vec![Move::rapid(Some(0.5), Some(1.0), Some(0.2)), Move::linear(None, None, Some(-0.1)), Move::linear(Some(3.5), None, None), Move::rapid(None, None, Some(0.2))], ..Default::default() }];
        project_paths(&mut tp, &r);
        let z_at = |x: f64| tp[0].moves.iter().filter(|m| m.x.is_some_and(|mx| (mx - x).abs() < 0.011) && m.z.is_some()).map(|m| m.z.unwrap()).next();
        assert!((z_at(1.0).unwrap() + 0.1).abs() < 1e-9, "on the top: as drawn");
        assert!((z_at(3.0).unwrap() + 0.6).abs() < 1e-9, "down in the low half: 0.1 below its surface");
        assert_eq!(tp[0].moves.last().unwrap().z, Some(0.2), "the lift stays");
    }
}

#[cfg(test)]
mod taper_rest_tests {
    use super::*;
    use crate::document::{Document, Op, OpType, Tool, ToolType};

    fn taper() -> Tool {
        Tool { kind: ToolType::TaperedBall, diameter: 0.25, radius: 0.25 / 25.4, angle: 5.12, stepdown: 0.1, feed_xy: 60.0, feed_z: 20.0, ..Default::default() }
    }

    #[test]
    fn the_tapered_profile_is_smooth_where_the_ball_meets_the_cone_and_reach_undoes_it() {
        let t = taper();
        let (r, a) = (t.radius, 5.12_f64.to_radians());
        let d = r * a.cos();
        let (lo, hi) = (t.ball_rise(d - 1e-10), t.ball_rise(d + 1e-10));
        assert!((lo - hi).abs() < 1e-8, "no step: {lo} {hi}");
        let slope = |x: f64| (t.ball_rise(x + 1e-9) - t.ball_rise(x - 1e-9)) / 2e-9;
        assert!((slope(d - 1e-7) - slope(d + 1e-7)).abs() < 0.05 * slope(d + 1e-5), "no kink");
        for h in [0.001, 0.005, 0.05, 0.3] {
            assert!((t.ball_rise(t.reach(h)) - h).abs() < 1e-9, "{h}");
        }
        assert_eq!(t.reach(5.0), 0.125, "never wider than the shank");
        assert!((t.cut_diameter() - 0.5 / 25.4).abs() < 1e-12);
    }

    /// A 0.4 in tall wall: the tapered bit never cuts into it, while a straight ball the size of its tip would come
    /// right down beside it (its cone would gouge the wall).
    #[test]
    fn a_tapered_ball_nose_keeps_its_cone_out_of_steep_walls() {
        // left half low (0), right half the surface (1): a vertical wall at x = 1
        let r = Relief { id: 1, x: 0.0, y: 0.0, w: 2.0, h: 0.5, depth: 0.4, nx: 400, ny: 100, height: (0..40_000).map(|i| if i % 400 < 200 { 0.0 } else { 1.0 }).collect(), ..Default::default() };
        let t = taper();
        let straight = Tool { kind: ToolType::BallNose, diameter: t.cut_diameter(), ..Default::default() };
        let (x, y) = (0.985, 0.25); // 0.015 in from the wall
        let zt = tip_height(&r, &t, x, y, 0.0);
        assert!(tip_height(&r, &straight, x, y, 0.0) < -0.39, "the straight tip reaches the floor");
        assert!(zt > -0.15, "the cone holds the tapered bit up: {zt}");
        // nowhere under the bit is the cutter below the model
        let (cw, ch) = (r.w / r.nx as f64, r.h / r.ny as f64);
        for iy in 0..r.ny {
            for ix in 0..r.nx {
                let (cx, cy) = (r.x + (ix as f64 + 0.5) * cw, r.y + (iy as f64 + 0.5) * ch);
                let d = (cx - x).hypot(cy - y);
                if d <= 0.125 {
                    assert!(zt + t.ball_rise(d) >= -r.depth * (1.0 - r.at(ix, iy) as f64) - 1e-9, "gouge at {cx},{cy}");
                }
            }
        }
    }

    /// A board with three narrow grooves (0.06 in wide): a 1/4 ball nose can't reach their bottoms; a 1/16 ball nose
    /// rest pass then cuts only in and next to the grooves, and nothing over the flats.
    fn grooves() -> (Document, f64) {
        let (nx, ny, w) = (500, 500, 5.0);
        let cell = w / nx as f64;
        let groove = |x: f64| [1.5, 2.5, 3.5].iter().any(|g| (x - g).abs() < 0.03);
        let height: Vec<f32> = (0..nx * ny).map(|i| if groove(((i % nx) as f64 + 0.5) * cell) { 0.0 } else { 1.0 }).collect();
        let mut d = Document::default();
        d.material.w = 6.0;
        d.material.h = 6.0;
        d.reliefs.push(Relief { id: 1, x: 0.5, y: 0.5, w, h: w, depth: 0.25, nx, ny, height, ..Default::default() });
        d.next_relief_id = 2;
        d.tools.clear();
        d.tools.push(Tool { kind: ToolType::BallNose, diameter: 0.25, stepdown: 0.1, feed_xy: 100.0, feed_z: 30.0, ..Default::default() });
        d.tools.push(Tool { kind: ToolType::BallNose, diameter: 0.0625, stepdown: 0.05, feed_xy: 60.0, feed_z: 20.0, ..Default::default() });
        d.ops.push(Op { kind: OpType::Relief, name: "Finish".into(), relief: 1, tool: 0, stepover: 0.1, ..Default::default() });
        d.ops.push(Op { kind: OpType::Relief, name: "Details".into(), relief: 1, tool: 1, stepover: 0.1, rest: true, ..Default::default() });
        (d, 0.5)
    }

    fn cut_xs(paths: &[crate::job::Toolpath]) -> Vec<f64> {
        paths.iter().flat_map(|p| p.moves.iter()).filter(|m| m.kind == crate::job::MoveType::Linear && m.z.is_some_and(|z| z < -0.01)).filter_map(|m| m.x).collect()
    }

    #[test]
    fn rest_machining_cuts_only_what_the_bigger_bit_left() {
        let (d, x0) = grooves();
        let g = crate::pipeline::regenerate(&d);
        assert!(g.warnings.iter().all(|w| !w.contains("rest machining")), "{:?}", g.warnings);
        let rest = &g.paths[1];
        let xs = cut_xs(rest);
        assert!(!xs.is_empty(), "the rest pass cuts");
        // every cutting move is within a bit or so of a groove: the flats between them are left alone
        for x in &xs {
            let near = [1.5, 2.5, 3.5].iter().map(|g| (x - (g + x0)).abs()).fold(f64::MAX, f64::min);
            assert!(near < 0.2, "cut over a flat at x = {x}");
        }
        // and all three grooves get cut
        for g in [1.5, 2.5, 3.5] {
            assert!(xs.iter().any(|x| (x - (g + x0)).abs() < 0.03), "groove at {g}");
        }
        let mut full = d.clone();
        full.ops[1].rest = false;
        let all = crate::pipeline::regenerate(&full);
        assert!(g.minutes[1] * 3.0 < all.minutes[1], "far less time than a full pass: {} vs {} min", g.minutes[1], all.minutes[1]);
    }

    #[test]
    fn rest_machining_with_nothing_before_it_warns_and_cuts_everything() {
        let (mut d, _) = grooves();
        d.ops.remove(0);
        let g = crate::pipeline::regenerate(&d);
        assert!(g.warnings.iter().any(|w| w.contains("rest machining needs an earlier 3D toolpath")), "{:?}", g.warnings);
        let mut plain = d.clone();
        plain.ops[0].rest = false;
        assert_eq!(g.paths[0], crate::pipeline::regenerate(&plain).paths[0]);
        // the switch survives a save
        let back = crate::project::load_project(&crate::project::save_project(&d)).unwrap();
        assert!(back.ops[0].rest);
        let mut t = d.clone();
        t.tools[0] = taper();
        let back = crate::project::load_project(&crate::project::save_project(&t)).unwrap();
        assert_eq!((back.tools[0].kind, back.tools[0].radius, back.tools[0].angle), (ToolType::TaperedBall, t.tools[0].radius, 5.12));
    }
}
