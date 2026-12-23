//! Ticket #236: a real part (a blade 200 × 80 × 15 mm whose top tapers to a thin edge all round, written in mm like a
//! CAD export) through import sizing, every 3D finish strategy and area, and the simulator: the carved board must be
//! the model, at the model's true size, never cut below it.
use gcarve_core::document::{Document, Material, Op, OpType, Relief, Tool, ToolType};
use gcarve_core::pipeline::regenerate;
use gcarve_core::relief::{guess_unit, rasterize_relief, size_to, Pt3, Triangle};
use gcarve_core::sim::simulate;

fn blade() -> Vec<Triangle> {
    let (a, b, h, n) = (100.0, 40.0, 15.0, 60);
    let z = |x: f64, y: f64| (h * (1.0 - (x / a) * (x / a)) * (1.0 - (y / b) * (y / b))).max(0.0);
    let mut t = Vec::new();
    for i in 0..n {
        for j in 0..n {
            let (x0, x1) = (-a + 2.0 * a * i as f64 / n as f64, -a + 2.0 * a * (i + 1) as f64 / n as f64);
            let (y0, y1) = (-b + 2.0 * b * j as f64 / n as f64, -b + 2.0 * b * (j + 1) as f64 / n as f64);
            let p = |x: f64, y: f64| Pt3 { x, y, z: z(x, y) };
            t.push(Triangle { a: p(x0, y0), b: p(x1, y0), c: p(x1, y1) });
            t.push(Triangle { a: p(x0, y0), b: p(x1, y1), c: p(x0, y1) });
        }
    }
    t
}

fn job(free: bool, way: u8, area: u8) -> (Document, Relief) {
    let tris = blade();
    let mut d = Document::default();
    d.material = Material { w: 24.0, h: 12.0, t: 0.75, ..Default::default() };
    d.sheets = vec![d.material.clone()];
    d.tools = vec![
        Tool { name: "ball".into(), kind: ToolType::BallNose, diameter: 0.25, feed_xy: 100.0, feed_z: 50.0, rpm: 18000, ..Default::default() },
        Tool { name: "flat".into(), kind: ToolType::EndMill, diameter: 0.25, feed_xy: 100.0, feed_z: 50.0, rpm: 18000, ..Default::default() },
    ];
    let mut r = Relief { id: 1, name: "blade".into(), free, ..Default::default() };
    r.unit = guess_unit(&tris, 24.0);
    let u = r.unit;
    assert!(size_to(&tris, &mut r, u));
    (r.x, r.y) = (8.0, 4.0);
    rasterize_relief(&tris, &mut r, 250_000);
    d.reliefs.push(r.clone());
    d.ops.push(Op { kind: OpType::Relief, name: "3D".into(), relief: 1, tool: 0, clear_tool: 1, stepover: 0.1, rough: true, rough_stepdown: 0.2, rough_stepover: 0.4, allowance: 0.02, relief_way: way, relief_area: area, depth: 0.75, ..Default::default() });
    (d, r)
}

#[test]
fn a_model_in_millimetres_comes_in_at_its_true_size() {
    let (_, r) = job(false, 0, 0);
    assert!((r.unit - 1.0 / 25.4).abs() < 1e-12, "read as mm");
    assert!((r.w - 200.0 / 25.4).abs() < 1e-6 && (r.h - 80.0 / 25.4).abs() < 1e-6 && (r.depth - 15.0 / 25.4).abs() < 1e-6, "{} {} {}", r.w, r.h, r.depth);
    // the same part exported in inches (numbers 25.4 times smaller) lands at the same size
    let small: Vec<Triangle> = blade().iter().map(|t| { let s = |p: Pt3| Pt3 { x: p.x / 25.4, y: p.y / 25.4, z: p.z / 25.4 }; Triangle { a: s(t.a), b: s(t.b), c: s(t.c) } }).collect();
    let mut q = Relief { unit: guess_unit(&small, 24.0), ..Default::default() };
    let u = q.unit;
    assert!(size_to(&small, &mut q, u));
    assert!(q.unit == 1.0 && (q.w - r.w).abs() < 1e-6 && (q.depth - r.depth).abs() < 1e-6);
}

#[test]
fn every_3d_strategy_carves_the_model_and_never_below_it() {
    // every combination with RELIEF_E2E_ALL=1 (about 70 s); a spread of them on every run
    let all = std::env::var("RELIEF_E2E_ALL").is_ok();
    for free in [false, true] {
        for way in 0..3u8 {
            for area in 0..3u8 {
                if !all && ![(false, 0, 0), (true, 2, 1), (true, 1, 2)].contains(&(free, way, area)) {
                    continue;
                }
                let (d, r) = job(free, way, area);
                let g = regenerate(&d);
                let what = format!("free {free} way {way} area {area}");
                assert!(!g.paths[0].is_empty(), "{what}: no toolpaths ({:?})", g.warnings);
                let sp: Vec<_> = g.paths[0].iter().map(|tp| (tp, &d.tools[if tp.tool >= 0 { tp.tool as usize } else { 0 }])).collect();
                let hf = simulate(&sp, &d.material, 1_500_000);
                let (mut gouge, mut left, mut n) = (0.0_f64, 0.0_f64, 0);
                // well inside the footprint (a bit radius + a little off the box edge, where a bit not let outside can't reach)
                let inset = 0.2;
                let mut y = r.y + inset;
                while y < r.y + r.h - inset {
                    let mut x = r.x + inset;
                    while x < r.x + r.w - inset {
                        let want = -r.surface_at(x, y);
                        let got = hf.sample(x, y) as f64;
                        gouge = gouge.max(got - want);
                        left = left.max(want - got);
                        n += 1;
                        x += 0.05;
                    }
                    y += 0.05;
                }
                let deepest = hf.depth.iter().cloned().fold(0.0_f32, f32::max) as f64;
                eprintln!("{what}: {n} points, cut too deep by {gouge:.4}, left standing {left:.4}, deepest {deepest:.3}, paths {}", g.paths[0].len());
                assert!(gouge < 0.02, "{what}: cut {gouge} below the model");
                assert!(left < 0.04, "{what}: {left} left uncut on the model");
                assert!(deepest <= d.material.t + 1e-6, "{what}: through the board");
            }
        }
    }
}

/// A 10 × 8 in relief full of separate hills (the hard case for staying down), 0.5 in deep
fn hills() -> (Document, Relief) {
    let (mut d, _) = job(false, 0, 0);
    let (nx, ny) = (800, 640);
    let height = (0..nx * ny).map(|i| {
        let (x, y) = ((i % nx) as f64 / 80.0, (i / nx) as f64 / 80.0);
        (0.35 + 0.65 * (x * 1.9).sin() * (y * 1.6).cos()).clamp(0.0, 1.0) as f32
    }).collect();
    let r = Relief { id: 1, name: "hills".into(), x: 2.0, y: 2.0, w: 10.0, h: 8.0, depth: 0.5, nx, ny, height, ..Default::default() };
    d.reliefs = vec![r.clone()];
    (d, r)
}

fn deep_hills() -> (Document, Relief) {
    let (mut d, mut r) = hills();
    (r.depth, d.material.t) = (2.0, 2.5);
    d.sheets = vec![d.material.clone()];
    d.reliefs = vec![r.clone()];
    (d, r)
}

/// (lifts, minutes, deepest any feed move dips below what the bit may touch, lowest height of a sideways rapid)
fn measure(tp: &gcarve_core::job::Toolpath, t: &Tool, r: &Relief, allowance: f64) -> (usize, f64, f64, f64) {
    use gcarve_core::job::MoveType;
    let (mut p, mut lifts, mut dip, mut low) = ([f64::NAN; 3], 0, 0.0_f64, f64::MAX);
    for m in &tp.moves {
        let q = [m.x.unwrap_or(p[0]), m.y.unwrap_or(p[1]), m.z.unwrap_or(p[2])];
        let d = (q[0] - p[0]).hypot(q[1] - p[1]);
        if m.kind == MoveType::Rapid {
            lifts += (q[2] > p[2] + 0.05) as usize;
            if d > 1e-9 {
                low = low.min(p[2]).min(q[2]);
            }
        } else if p[0].is_finite() {
            let n = (d / 0.02).ceil().max(1.0) as usize;
            for k in 0..=n {
                let f = k as f64 / n as f64;
                let at = |i: usize| p[i] + (q[i] - p[i]) * f;
                dip = dip.max(gcarve_core::relief::tip_height(r, t, at(0), at(1), allowance) - at(2));
            }
        }
        p = q;
    }
    let motion = gcarve_core::order::Motion { rapid_ipm: 200.0, accel: 20.0 };
    (lifts, gcarve_core::order::estimate_minutes_with(tp, t.feed_xy, t.feed_z, motion), dip, low)
}

/// The board after `tp` with a flat bit, on a 0.02 in grid (height at each point), and the hardest going of any sideways
/// feed move: wood removed per inch (sq in; a full-width slot of one layer = the bit's width x the layer), over 0.1 in
fn carve(tp: &gcarve_core::job::Toolpath, rad: f64, m: &Material) -> (Vec<f64>, usize, f64) {
    const S: f64 = 0.02;
    let (nx, ny) = ((m.w / S) as usize + 1, (m.h / S) as usize + 1);
    let (mut top, mut worst, mut p) = (vec![0.0_f64; nx * ny], 0.0_f64, [f64::NAN; 3]);
    let (mut gone, mut way) = (0.0, 0.0);
    for mv in &tp.moves {
        let q = [mv.x.unwrap_or(p[0]), mv.y.unwrap_or(p[1]), mv.z.unwrap_or(p[2])];
        let d = (q[0] - p[0]).hypot(q[1] - p[1]);
        if mv.kind == gcarve_core::job::MoveType::Linear && p[0].is_finite() {
            let n = (d / S).ceil().max(1.0) as usize;
            for k in 0..=n {
                let f = k as f64 / n as f64;
                let c = [p[0] + (q[0] - p[0]) * f, p[1] + (q[1] - p[1]) * f, p[2] + (q[2] - p[2]) * f];
                let r = |v: f64| (((v - rad) / S).ceil().max(0.0) as usize, ((v + rad) / S).floor().max(0.0) as usize);
                let ((i0, i1), (j0, j1)) = (r(c[0]), r(c[1]));
                for j in j0..=j1.min(ny - 1) {
                    for i in i0..=i1.min(nx - 1) {
                        let t = &mut top[j * nx + i];
                        if (i as f64 * S - c[0]).hypot(j as f64 * S - c[1]) <= rad && *t > c[2] {
                            if d > 1e-9 {
                                gone += (*t - c[2]) * S * S;
                            }
                            *t = c[2];
                        }
                    }
                }
                if k > 0 {
                    way += d / n as f64;
                }
                if way >= 0.1 {
                    if gone / way > worst {
                        worst = gone / way;
                        if std::env::var("LOAD").is_ok() {
                            eprintln!("  {worst:.3} at {c:.3?}, move {p:.3?} to {q:.3?}");
                        }
                    }
                    (gone, way) = (0.0, 0.0);
                }
            }
        }
        p = q;
    }
    (top, nx, worst)
}

#[test]
fn roughing_stays_down_between_cuts_without_gouging_or_biting_deeper() {
    // inbox #471: every row ended with a lift (blade 108, hills 421)
    for (name, mk, most) in [("blade", (|| job(true, 0, 0)) as fn() -> (Document, Relief), 20), ("hills", hills, 60), ("deep hills", deep_hills, 200)] {
        for stepover in [0.4, 0.9] {
            let mut left = Vec::new();
            for way in [0, 1] {
                let (mut d, r) = mk();
                (d.ops[0].rough_way, d.ops[0].rough_stepover) = (way, stepover);
                let g = regenerate(&d);
                let tp = &g.paths[0][0];
                let what = format!("{name} stepover {stepover} way {way}");
                let (lifts, min, dip, low) = measure(tp, &d.tools[1], &r, 0.02);
                let (top, nx, load) = carve(tp, 0.125, &d.material);
                // wood left over the model, all of it added up
                let sum: f64 = top.iter().enumerate().map(|(k, z)| ((k % nx) as f64 * 0.02, (k / nx) as f64 * 0.02, z)).filter(|(x, y, _)| *x > r.x && *x < r.x + r.w && *y > r.y && *y < r.y + r.h).map(|(x, y, z)| z - r.surface_at(x, y)).sum();
                eprintln!("{what}: {lifts} lifts, {min:.1} min, dip {dip:.4}, load {load:.3}, left {sum:.0}");
                assert!(lifts <= most, "{what}: {lifts} lifts");
                assert!(dip < 0.001, "{what}: {dip} into the allowance");
                assert!(low >= d.material.retract_z - 1e-9, "{what}: a rapid at {low}");
                assert!(load <= 1.4 * d.tools[1].diameter * d.ops[0].rough_stepdown, "{what}: {load} sq in of wood met at once");
                left.push(sum);
            }
            assert!(left[1] < left[0] * 1.1, "{name} {stepover}: laps leave {} where rows leave {}", left[1], left[0]);
        }
    }
}

#[test]
fn the_exported_file_of_a_3d_job_never_goes_below_the_model() {
    // the G-code itself, read back: arcs are fitted and numbers rounded after the toolpath is made (inbox #471)
    let posts = gcarve_core::postdef::post_library();
    let post = posts.iter().find(|p| p.id == "grbl-in").expect("grbl");
    for (name, (mut d, r)) in [("blade", job(true, 0, 0)), ("hills", hills()), ("deep hills", deep_hills())] {
        for way in [0, 1] {
            d.ops[0].rough_way = way;
            let g = regenerate(&d);
            let out = gcarve_core::pipeline::export(&d, &g, "x", "t", 0.0, post);
            assert!(out.safety.is_empty(), "{name}: {:?}", out.safety);
            assert_eq!(out.files.len(), 2, "one file per bit");
            for (k, f) in out.files.iter().enumerate() {
                let p = gcarve_core::gcode::parse_program(&f.text, 200.0);
                assert!(p.errors.is_empty() && p.spindle_off_at_end, "{name}: {:?}", p.errors);
                let (t, allowance) = if k == 0 { (&d.tools[1], 0.02) } else { (&d.tools[0], 0.0) };
                let (mut dip, mut at) = (0.0_f64, 0);
                for m in &p.motions {
                    let pts = gcarve_core::gcode::motion_points(m, 0.0005);
                    for w in std::iter::once(m.from).chain(pts).collect::<Vec<_>>().windows(2) {
                        let n = ((w[1].x - w[0].x).hypot(w[1].y - w[0].y) / 0.02).ceil().max(1.0);
                        for i in 0..=n as usize {
                            let f = i as f64 / n;
                            let (x, y, z) = (w[0].x + (w[1].x - w[0].x) * f, w[0].y + (w[1].y - w[0].y) * f, w[0].z + (w[1].z - w[0].z) * f);
                            let low = if z < 0.0 { gcarve_core::relief::tip_height(&r, t, x, y, allowance) - z } else { 0.0 };
                            if low > dip {
                                (dip, at) = (low, m.line);
                            }
                        }
                    }
                }
                eprintln!("{name} way {way} file {k}: {} moves, {dip:.4} below at line {at}: {:?}", p.motions.len(), f.text.lines().skip((at as usize).saturating_sub(3)).take(4).collect::<Vec<_>>());
                // finishing rows on a 65 degree wall dip 0.0031 between samples (0.0014 across the wall)
                assert!(dip < if k == 0 { 0.0025 } else { 0.0035 }, "{name} way {way} file {k}: {dip} too low at line {at}");
            }
        }
    }
}

/// `cargo test --release -p gcarve-core --test relief_e2e time_to_work_out -- --ignored --nocapture`: 40 x 30 in
#[test]
#[ignore]
fn time_to_work_out() {
    let (mut d, _) = hills();
    (d.material.w, d.material.h) = (48.0, 36.0);
    d.sheets = vec![d.material.clone()];
    (d.reliefs[0].w, d.reliefs[0].h) = (40.0, 30.0);
    d.ops[0].stepover = 0.4;
    for way in [0, 1] {
        d.ops[0].rough_way = way;
        let t = std::time::Instant::now();
        let g = regenerate(&d);
        println!("way {way}: {:?}, {} moves", t.elapsed(), g.paths[0].iter().map(|p| p.moves.len()).sum::<usize>());
    }
}

/// `cargo test --release -p gcarve-core --test relief_e2e lifts_and_time -- --ignored --nocapture`
#[test]
#[ignore]
fn lifts_and_time() {
    let laps = |(mut d, r): (Document, Relief)| {
        d.ops[0].rough_way = 1;
        (d, r)
    };
    for (name, (d, r)) in [("blade", job(false, 0, 0)), ("blade, laps finish", job(false, 2, 0)), ("blade, laps rough", laps(job(false, 0, 0))), ("hills", hills()), ("hills, laps rough", laps(hills()))] {
        for tp in &regenerate(&d).paths[0] {
            let rough = tp.tool >= 0;
            let (lifts, min, dip, low) = measure(tp, &d.tools[rough as usize], &r, if rough { 0.02 } else { 0.0 });
            println!("{name:20} {:12} {lifts:5} lifts  {min:6.1} min  {:7} moves  dip {dip:.4}  lowest rapid {low:.3}", tp.name, tp.moves.len());
        }
    }
}
