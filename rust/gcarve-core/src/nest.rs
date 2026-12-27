// "From whom the whole body fitly joined together and compacted by that which every joint supplieth" Ephesians 4:16 (KJV)
//! True-shape nesting (C++ core/nest.*): bottom-left placement using no-fit polygons (Clipper2 Minkowski sums).

use std::collections::HashMap;
use std::f64::consts::PI;

use clipper2_rust::{
    area, difference_d, get_bounds_path, inflate_paths_d, intersect_d, is_positive, minkowski_sum_d, simplify_path, union_subjects_d, EndType, FillRule, JoinType,
    PathD, PathsD, PointD,
};

use crate::geom::Pt;

const PREC: i32 = 4; // 1e-4 in

/// Closed outer polygon of the part (inches); holes are not needed.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct NestPart {
    pub outline: Vec<Pt>,
}

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct NestPlacement {
    pub placed: bool,
    /// radians, applied about the origin first
    pub rotation: f64,
    /// then translate by this
    pub offset: Pt,
    /// mirrored left to right (about x = 0) before the rotation
    pub mirror: bool,
}

fn to_path(pts: &[Pt]) -> PathD {
    pts.iter().map(|q| PointD::new(q.x, q.y)).collect()
}
fn map(p: &PathD, f: impl Fn(&PointD) -> PointD) -> PathD {
    p.iter().map(f).collect()
}

/// Largest path of a set (the inflated outline may come back with slivers).
fn largest(ps: &PathsD) -> PathD {
    let mut best = PathD::new();
    let mut ba = -1.0;
    for p in ps {
        let a = area(p).abs();
        if a > ba {
            ba = a;
            best = p.clone();
        }
    }
    best
}

/// rot_step_deg: 0 = no rotation, 90 = try 0/90/180/270, 45, 15 ... Parts are tried largest-area first.
/// ponytail: single sheet, bottom-left heuristic over NFP vertices, not a genetic optimiser. Runs to the end: with many
/// different parts that takes seconds, so an app with a window should step a `Nester` itself.
pub fn nest_shapes(parts: &[NestPart], sheet_w: f64, sheet_h: f64, gap: f64, margin: f64, rot_step_deg: i32) -> Vec<NestPlacement> {
    nest_shapes_with(parts, sheet_w, sheet_h, gap, margin, rot_step_deg, false, None)
}

/// `nest_shapes`, also trying each part mirrored when `mirror` (VCarve "Mirror parts to find best fit"), and only
/// inside the closed `boundary` when given (VCarve "Nest boundary": an offcut's outline)
#[allow(clippy::too_many_arguments)]
pub fn nest_shapes_with(parts: &[NestPart], sheet_w: f64, sheet_h: f64, gap: f64, margin: f64, rot_step_deg: i32, mirror: bool, boundary: Option<&[Pt]>) -> Vec<NestPlacement> {
    let mut n = Nester::new(parts, sheet_w, sheet_h, gap, margin, rot_step_deg, mirror, boundary);
    while !n.step() {}
    n.placements().to_vec()
}

/// One outline as it is laid down (a part turned / mirrored), its lowest-left corner (gap included) at 0, 0. Parts that
/// look the same share it.
struct Variant {
    /// grown by half the gap, with few points
    path: PathD,
    w: f64,
    h: f64,
    /// how many parts may lie like this
    users: usize,
    /// where the corner may still go, with the first `seen` placed parts taken out; None = not worked out yet
    free: Option<PathsD>,
    seen: usize,
}

struct Lie {
    variant: usize,
    rot: f64,
    mirror: bool,
    /// the turned part's own lowest-left corner, gap included
    corner: Pt,
}

/// True-shape nesting in small steps, so a window can show how far it is and stop it: `while !n.step() {}`.
pub struct Nester {
    variants: Vec<Variant>,
    lies: Vec<Vec<Lie>>,
    order: Vec<usize>,
    /// the part being placed (in `order`), the lie being looked at, and what is to be taken out of its free area
    at: usize,
    lie: usize,
    pending: PathsD,
    /// (variant, corner) of what is on the sheet
    placed: Vec<(usize, Pt)>,
    /// no-go areas of a pair of variants, kept where they come back
    pairs: HashMap<(usize, usize), PathsD>,
    area: [f64; 4],
    boundary: Option<PathD>,
    out: Vec<NestPlacement>,
}

impl Nester {
    #[allow(clippy::too_many_arguments)]
    pub fn new(parts: &[NestPart], sheet_w: f64, sheet_h: f64, gap: f64, margin: f64, rot_step_deg: i32, mirror: bool, boundary: Option<&[Pt]>) -> Self {
        let boundary: Option<PathD> = boundary.map(to_path).filter(|b| b.len() >= 3).map(|mut b| {
            if !is_positive(&b) {
                b.reverse();
            }
            b
        });
        let areas: Vec<f64> = parts.iter().map(|p| area(&to_path(&p.outline)).abs()).collect();
        let mut order: Vec<usize> = (0..parts.len()).collect();
        order.sort_by(|&a, &b| areas[b].total_cmp(&areas[a]));
        let mut rots = vec![0.0];
        if rot_step_deg > 0 {
            rots.extend((1..).map(|k| k * rot_step_deg).take_while(|&d| d < 360).map(|d| d as f64 * PI / 180.0));
        }
        let half = gap / 2.0;
        let mut variants: Vec<Variant> = Vec::new();
        let mut known: HashMap<Vec<(i64, i64)>, usize> = HashMap::new();
        let mut lies = Vec::new();
        for part in parts {
            let plain = to_path(&part.outline);
            let mut mine: Vec<Lie> = Vec::new();
            for (flip, &rot) in [false, true].into_iter().filter(|f| (!*f || mirror) && plain.len() >= 3).flat_map(|f| rots.iter().map(move |r| (f, r))) {
                let mut base = if flip { map(&plain, |q| PointD::new(-q.x, q.y)) } else { plain.clone() };
                if !is_positive(&base) {
                    base.reverse();
                }
                let (s, c) = rot.sin_cos();
                let r = map(&base, |q| PointD::new(c * q.x - s * q.y, s * q.x + c * q.y));
                let b = get_bounds_path(&r);
                let corner = Pt { x: b.left - half, y: b.top - half }; // (RectD top = min y here)
                let r = map(&r, |q| PointD::new(q.x - corner.x, q.y - corner.y));
                // the same outline again (a copy, or a rectangle turned half round), whatever point it starts at
                let mut key: Vec<(i64, i64)> = r.iter().map(|q| ((q.x * 1e3).round() as i64, (q.y * 1e3).round() as i64)).collect();
                let first = (0..key.len()).min_by_key(|&k| key[k]).unwrap_or(0);
                key.rotate_left(first);
                let variant = *known.entry(key).or_insert_with(|| {
                    variants.push(Variant { path: grown(r, half), w: b.width() + gap, h: b.height() + gap, users: 0, free: None, seen: 0 });
                    variants.len() - 1
                });
                if mine.iter().all(|l| l.variant != variant) {
                    variants[variant].users += 1;
                    mine.push(Lie { variant, rot, mirror: flip, corner });
                }
            }
            lies.push(mine);
        }
        let area = [margin, margin, sheet_w - margin, sheet_h - margin];
        Nester { variants, lies, order, at: 0, lie: 0, pending: Vec::new(), placed: Vec::new(), pairs: HashMap::new(), area, boundary, out: vec![NestPlacement::default(); parts.len()] }
    }

    /// parts looked at, and how many there are
    pub fn progress(&self) -> (usize, usize) {
        (self.at, self.order.len())
    }
    pub fn placements(&self) -> &[NestPlacement] {
        &self.out
    }
    /// does the part fit an empty sheet in any direction?
    pub fn fits(&self, part: usize) -> bool {
        self.lies[part].iter().any(|l| self.on_sheet(l.variant))
    }
    fn on_sheet(&self, v: usize) -> bool {
        let ([x0, y0, x1, y1], v) = (self.area, &self.variants[v]);
        !v.path.is_empty() && v.w <= x1 - x0 + 1e-9 && v.h <= y1 - y0 + 1e-9
    }
    /// The parts that found no place, on an empty sheet of the same size (`placements` then speaks of that one).
    pub fn next_sheet(&mut self) {
        let out = std::mem::replace(&mut self.out, vec![NestPlacement::default(); self.lies.len()]);
        self.order.retain(|&i| !out[i].placed);
        (self.at, self.lie) = (0, 0);
        self.pending.clear();
        self.placed.clear();
        for v in &mut self.variants {
            (v.free, v.seen) = (None, 0);
        }
    }

    /// A little of the work (a few milliseconds); true = done.
    pub fn step(&mut self) -> bool {
        let Some(&part) = self.order.get(self.at) else { return true };
        if let Some(l) = self.lies[part].get(self.lie) {
            let v = l.variant;
            if !self.on_sheet(v) {
                self.lie += 1;
                return false;
            }
            if self.variants[v].free.is_none() {
                self.variants[v].free = Some(self.whole(v));
                return false;
            }
            let var = &self.variants[v];
            let full = var.free.as_ref().is_some_and(|f| f.is_empty());
            if !full && var.seen < self.placed.len() && self.pending.len() < 24 {
                let (a, at) = self.placed[var.seen];
                let no = match self.pairs.get(&(a, v)) {
                    Some(no) => no.clone(),
                    None => {
                        let no = no_go(&self.variants[a].path, &var.path);
                        if self.variants[a].users > 1 {
                            self.pairs.insert((a, v), no.clone());
                        }
                        no
                    }
                };
                self.pending.extend(no.iter().map(|p| map(p, |q| PointD::new(q.x + at.x, q.y + at.y))));
                self.variants[v].seen += 1;
                return false;
            }
            if !self.pending.is_empty() {
                let no = std::mem::take(&mut self.pending);
                if let Some(f) = &mut self.variants[v].free {
                    *f = difference_d(f, &no, FillRule::NonZero, PREC);
                }
                return false;
            }
            self.lie += 1;
            return false;
        }
        // every lie is worked out: the lowest, then the leftmost place of them all
        let mut best: Option<(Pt, &Lie)> = None;
        for l in self.lies[part].iter().filter(|l| self.on_sheet(l.variant)) {
            for q in self.variants[l.variant].free.iter().flatten().flatten() {
                if best.as_ref().is_none_or(|(b, _)| q.y < b.y - 1e-9 || ((q.y - b.y).abs() <= 1e-9 && q.x < b.x - 1e-9)) {
                    best = Some((Pt { x: q.x, y: q.y }, l));
                }
            }
        }
        if let Some((p, l)) = best {
            self.out[part] = NestPlacement { placed: true, rotation: l.rot, offset: Pt { x: p.x - l.corner.x, y: p.y - l.corner.y }, mirror: l.mirror };
            self.placed.push((l.variant, p));
        }
        (self.at, self.lie) = (self.at + 1, 0);
        self.at == self.order.len()
    }

    /// where the corner of `v` may go on the empty sheet
    fn whole(&self, v: usize) -> PathsD {
        let ([x0, y0, x1, y1], v) = (self.area, &self.variants[v]);
        let (x2, y2) = ((x1 - v.w).max(x0), (y1 - v.h).max(y0));
        let sheet: PathsD = vec![vec![PointD::new(x0, y0), PointD::new(x2, y0), PointD::new(x2, y2), PointD::new(x0, y2)]];
        let Some(bp) = &self.boundary else { return sheet };
        // inside the boundary: the reference point's own spot inside it, and the part crossing none of its edge
        let neg = map(&v.path, |q| PointD::new(-q.x, -q.y));
        let within = vec![map(bp, |q| PointD::new(q.x - v.path[0].x, q.y - v.path[0].y))];
        let crossing = union_subjects_d(&minkowski_sum_d(&neg, bp, true, PREC), FillRule::NonZero, PREC);
        intersect_d(&sheet, &difference_d(&within, &crossing, FillRule::NonZero, PREC), FillRule::NonZero, PREC)
    }
}

/// Where the corner of `b` may not go with `a` lying at 0, 0.
fn no_go(a: &PathD, b: &PathD) -> PathsD {
    let neg = map(b, |q| PointD::new(-q.x, -q.y));
    // Clipper's Minkowski sum sweeps the part along the placed part's OUTLINE: positions where the new part would sit
    // wholly inside a larger placed part touch no outline and were left "free" (a small part got nested on top of a big
    // one). Such a position puts every point of the new part inside the placed one, so the placed outline shifted by one
    // of the new part's own points covers those positions.
    let mut v = minkowski_sum_d(&neg, a, true, PREC);
    // And the other way round, the placed part inside the new one. A few points of each: with one, two nearly equal
    // parts left a pinhole where they lie exactly on each other, and that is where the second one went.
    for k in 0..4 {
        let (p, q) = (b[k * b.len() / 4], a[k * a.len() / 4]);
        v.push(map(a, |r| PointD::new(r.x - p.x, r.y - p.y)));
        v.push(map(&neg, |r| PointD::new(r.x + q.x, r.y + q.y)));
    }
    let tiny = area(a).abs().min(area(b).abs()) * 1e-5;
    union_subjects_d(&v, FillRule::NonZero, PREC).into_iter().filter(|p| area(p).abs() > tiny).collect()
}

/// The outline grown by at least `half` with as few points as that allows: the work goes with the points of one part
/// times the points of the other, and every rounded corner came with dozens (a few curved parts took minutes).
fn grown(r: PathD, half: f64) -> PathD {
    let b = get_bounds_path(&r);
    let size = b.width().max(b.height());
    let mut eps = half * 0.1;
    let r = vec![r];
    loop {
        // at most eps / 2 is lost on the round corners and eps / 2 on the points left out
        let d = half + eps;
        let g = if d > 0.0 { largest(&inflate_paths_d(&r, d, JoinType::Round, EndType::Polygon, 2.0, PREC, eps / 2.0)) } else { r[0].clone() };
        let g = if eps > 0.0 { simplify_path(&g, eps / 2.0, true) } else { g };
        if g.len() <= 80 || eps > size * 0.02 {
            return g;
        }
        eps = (eps * 1.6).max(size * 0.001);
    }
}

#[cfg(test)]
mod overlap_tests {
    use super::*;

    #[test]
    fn parts_nest_only_inside_the_boundary() {
        use crate::geom::pt;
        // a triangular offcut on a 20 x 10 sheet: squares must stay inside it
        let tri = [pt(0.0, 0.0), pt(10.0, 0.0), pt(0.0, 10.0)];
        let sq = vec![pt(0.0, 0.0), pt(1.0, 0.0), pt(1.0, 1.0), pt(0.0, 1.0)];
        let parts: Vec<NestPart> = (0..12).map(|_| NestPart { outline: sq.clone() }).collect();
        let places = nest_shapes_with(&parts, 20.0, 10.0, 0.0, 0.0, 0, false, Some(&tri));
        let n = places.iter().filter(|p| p.placed).count();
        assert!(n >= 8, "{n} placed");
        for p in places.iter().filter(|p| p.placed) {
            for q in &sq {
                let (x, y) = (q.x + p.offset.x, q.y + p.offset.y);
                assert!(x >= -1e-6 && y >= -1e-6 && x + y <= 10.0 + 1e-6, "({x}, {y}) is outside the offcut");
            }
        }
    }

    #[test]
    fn mirrored_placements_stay_on_the_sheet_and_apart() {
        use crate::geom::pt;
        // an L-shaped (handed) part, eight of them on a sheet just big enough
        let l = vec![pt(0.0, 0.0), pt(3.0, 0.0), pt(3.0, 1.0), pt(1.0, 1.0), pt(1.0, 2.0), pt(0.0, 2.0)];
        let parts: Vec<NestPart> = (0..8).map(|_| NestPart { outline: l.clone() }).collect();
        let places = nest_shapes_with(&parts, 10.0, 6.0, 0.1, 0.1, 90, true, None);
        let placed: Vec<Vec<Pt>> = places.iter().zip(&parts).filter(|(p, _)| p.placed).map(|(p, part)| {
            let (s, c) = p.rotation.sin_cos();
            part.outline.iter().map(|q| { let x = if p.mirror { -q.x } else { q.x }; pt(c * x - s * q.y + p.offset.x, s * x + c * q.y + p.offset.y) }).collect()
        }).collect();
        assert_eq!(placed.len(), 8);
        for o in &placed {
            assert!(o.iter().all(|q| q.x > 0.0 && q.x < 10.0 && q.y > 0.0 && q.y < 6.0), "{o:?}");
        }
        let paths: Vec<PathD> = placed.iter().map(|o| to_path(o)).collect();
        for a in 0..paths.len() {
            for b in a + 1..paths.len() {
                let both = clipper2_rust::intersect_d(&vec![paths[a].clone()], &vec![paths[b].clone()], FillRule::NonZero, PREC);
                assert!(both.iter().map(|p| area(p).abs()).sum::<f64>() < 1e-6, "parts {a} and {b} overlap");
            }
        }
    }

    /// placed outline of part i
    fn placed(parts: &[NestPart], out: &[NestPlacement], i: usize) -> Vec<Pt> {
        let (s, c) = out[i].rotation.sin_cos();
        parts[i].outline.iter().map(|q| Pt { x: c * q.x - s * q.y + out[i].offset.x, y: s * q.x + c * q.y + out[i].offset.y }).collect()
    }

    #[test]
    fn a_small_part_is_never_nested_on_top_of_a_bigger_one() {
        // a 16 x 14 rectangle, a pentagon that would fit inside it, and a small square: all must end up apart
        let rect = vec![Pt { x: 0.0, y: 0.0 }, Pt { x: 16.0, y: 0.0 }, Pt { x: 16.0, y: 14.0 }, Pt { x: 0.0, y: 14.0 }];
        let pent: Vec<Pt> = (0..5).map(|k| { let a = k as f64 * std::f64::consts::TAU / 5.0 + 0.3; Pt { x: 40.0 + 6.5 * a.cos(), y: 40.0 + 6.5 * a.sin() } }).collect();
        let small = vec![Pt { x: 0.0, y: 0.0 }, Pt { x: 3.0, y: 0.0 }, Pt { x: 3.0, y: 3.0 }, Pt { x: 0.0, y: 3.0 }];
        let parts = [NestPart { outline: rect }, NestPart { outline: pent }, NestPart { outline: small }];
        for rot in [0, 90] {
            let out = nest_shapes(&parts, 48.0, 48.0, 0.25, 0.5, rot);
            assert!(out.iter().all(|p| p.placed));
            let shapes: Vec<PathD> = (0..3).map(|i| placed(&parts, &out, i).iter().map(|q| PointD::new(q.x, q.y)).collect()).collect();
            for i in 0..3 {
                for j in i + 1..3 {
                    let both = clipper2_rust::intersect_d(&vec![shapes[i].clone()], &vec![shapes[j].clone()], FillRule::NonZero, PREC);
                    let overlap: f64 = both.iter().map(|p| area(p).abs()).sum();
                    assert!(overlap < 1e-6, "rotation step {rot}: parts {i} and {j} overlap by {overlap:.3} sq in");
                }
            }
        }
    }

    fn blobs(n: usize) -> Vec<NestPart> {
        let blob = |i: usize| (0..120).map(|k| { let t = k as f64 * std::f64::consts::TAU / 120.0; let r = 9.0 + i as f64 * 0.05 + 2.0 * (t * (3 + i % 4) as f64).sin(); Pt { x: r * t.cos(), y: r * t.sin() } }).collect();
        (0..n).map(|i| NestPart { outline: blob(i) }).collect()
    }

    /// GBurn ticket #515: five curved parts took 24 s, a dozen many minutes; the work must not grow back
    #[test]
    fn curved_parts_nest_apart_on_few_points() {
        let parts = blobs(12);
        let n = Nester::new(&parts, 150.0, 100.0, 3.0, 3.0, 90, false, None);
        assert!(n.variants.iter().all(|v| v.path.len() <= 80), "{:?}", n.variants.iter().map(|v| v.path.len()).max());
        let out = nest_shapes(&parts, 150.0, 100.0, 3.0, 3.0, 90);
        assert!(out.iter().all(|p| p.placed), "{out:?}");
        let all: Vec<Vec<Pt>> = (0..parts.len()).map(|i| placed(&parts, &out, i)).collect();
        for (i, a) in all.iter().enumerate() {
            assert!(a.iter().all(|q| q.x > 4.49 && q.y > 4.49 && q.x < 145.51 && q.y < 95.51), "part {i} is over the edge");
            for b in &all[..i] {
                // outline points 0.5 apart: the gap of 3 less what that leaves out
                let near = a.iter().flat_map(|p| b.iter().map(move |q| (p.x - q.x).hypot(p.y - q.y))).fold(f64::MAX, f64::min);
                assert!(near > 2.95, "{near}");
            }
        }
    }

    #[test]
    fn copies_are_worked_out_once_and_the_rest_goes_on_the_next_sheet() {
        let sq = |s: f64, x: f64| NestPart { outline: vec![Pt { x, y: 0.0 }, Pt { x: x + s, y: 0.0 }, Pt { x: x + s, y: s }, Pt { x, y: s }] };
        let mut parts: Vec<NestPart> = (0..7).map(|k| sq(40.0, k as f64 * 400.0)).collect();
        parts.push(sq(200.0, 0.0));
        let mut n = Nester::new(&parts, 100.0, 100.0, 3.0, 3.0, 90, false, None);
        assert_eq!(n.variants.len(), 2, "a square is the same turned, and so are its copies");
        assert!(n.fits(0) && !n.fits(7));
        let mut sheets = Vec::new();
        for _ in 0..3 {
            while !n.step() {}
            sheets.push(n.placements().iter().filter(|p| p.placed).count());
            n.next_sheet();
        }
        assert_eq!(sheets, [4, 3, 0]);
    }

    /// any mix of shapes, sizes and gaps: nothing overlaps, nothing leaves the sheet
    #[test]
    fn random_parts_never_overlap() {
        let mut seed = 7u64;
        let mut rnd = move |lo: f64, hi: f64| { seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407); lo + (hi - lo) * ((seed >> 33) as f64 / (1u64 << 31) as f64) };
        for round in 0..30 {
            let same = rnd(0.0, 1.0) < 0.4; // nearly equal parts now and then
            let parts: Vec<NestPart> = (0..9).map(|_| {
                let (m, size, x) = (rnd(3.0, 14.0) as usize, if same { 9.0 + rnd(0.0, 0.01) } else { rnd(3.0, 25.0) }, rnd(-300.0, 300.0));
                let m = if same { 8 } else { m };
                NestPart { outline: (0..m).map(|k| { let (t, r) = (k as f64 * std::f64::consts::TAU / m as f64, if same { size } else { size * rnd(0.3, 1.0) }); Pt { x: x + r * t.cos(), y: r * t.sin() } }).collect() }
            }).collect();
            let (gap, turn) = ([0.0, 0.5, 3.0][round % 3], [0, 90, 45][round / 3 % 3]);
            let out = nest_shapes_with(&parts, 90.0, 80.0, gap, 2.0, turn, false, None);
            assert!(out.iter().filter(|p| p.placed).count() > 2, "round {round}");
            let all: Vec<(usize, PathD)> = (0..parts.len()).filter(|&i| out[i].placed).map(|i| (i, to_path(&placed(&parts, &out, i)))).collect();
            for (k, (i, a)) in all.iter().enumerate() {
                assert!(a.iter().all(|q| q.x > 1.99 && q.y > 1.99 && q.x < 88.01 && q.y < 78.01), "round {round}: {i} over the edge");
                for (j, b) in &all[..k] {
                    let both = intersect_d(&vec![a.clone()], &vec![b.clone()], FillRule::NonZero, PREC);
                    let o: f64 = both.iter().map(|p| area(p).abs()).sum();
                    assert!(o < 0.02, "round {round} gap {gap} turn {turn} same {same}: {i} on {j} by {o}");
                }
            }
        }
    }
}
