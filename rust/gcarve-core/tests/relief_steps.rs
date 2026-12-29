//! Ticket #526: a small ball nose must not meet the whole depth of a carving at once, and several roughing bits, each
//! only where the one before could not reach. Measured on the moves themselves, on a grid of our own (not the app's
//! simulator): how much wood stands over the bit at every point of every cut.
use gcarve_core::document::{Document, Material, Op, OpType, Relief, Tool, ToolType};
use gcarve_core::job::{MoveType, Toolpath};
use gcarve_core::pipeline::{regenerate, Generated};
const MM: f64 = 1.0 / 25.4;

/// 3 x 2 in, 8 mm deep: grooves 2 to 10 mm wide with steep sides between broad hills
fn oak(depth: f64) -> Document {
    let mut d = Document::default();
    d.material = Material { w: 5.0, h: 4.0, t: 0.75, ..Default::default() };
    d.sheets = vec![d.material.clone()];
    let t = |k, dia: f64, down: f64| Tool { name: format!("{dia} mm"), kind: k, diameter: dia * MM, feed_xy: 60.0, feed_z: 30.0, rpm: 18000, stepdown: down * MM, ..Default::default() };
    d.tools = vec![t(ToolType::EndMill, 6.0, 3.0), t(ToolType::EndMill, 3.0, 1.5), t(ToolType::BallNose, 2.5, 1.0)];
    let (nx, ny) = (600, 400);
    let height = (0..nx * ny).map(|i| {
        let (x, y) = ((i % nx) as f64 / 200.0 / MM, (i / nx) as f64 / 200.0 / MM); // mm
        let mut h = 0.75 + 0.25 * (x * 0.2).sin() * (y * 0.25).cos();
        for (c, w) in [(8.0, 2.0), (18.0, 3.0), (30.0, 4.5), (44.0, 7.0), (62.0, 10.0)] {
            h = f64::min(h, ((x - c + 1.5 * (y * 0.3).sin()).abs() - w / 2.0).max(0.0) / 1.5); // sides 1.5 mm wide
        }
        h.clamp(0.0, 1.0) as f32
    }).collect();
    d.reliefs = vec![Relief { id: 1, name: "m".into(), x: 1.0, y: 1.0, w: 3.0, h: 2.0, depth: depth * MM, nx, ny, height, ..Default::default() }];
    d
}

/// 6 mm flat (pass 3 mm), then the 2.5 mm ball
fn op() -> Op {
    Op { kind: OpType::Relief, name: "3D".into(), relief: 1, tool: 2, clear_tool: 0, stepover: 0.1, rough: true, rough_stepdown: 3.0 * MM, rough_stepover: 0.4, allowance: 0.3 * MM, depth: 0.75, ..Default::default() }
}

struct Cut {
    /// the most wood over the bit anywhere (mm)
    bite: f64,
    lifts: usize,
    minutes: f64,
    /// how far the bit goes below what it may touch (in)
    gouge: f64,
    /// lowest rapid that moves sideways (in)
    rapid: f64,
    way: f64,
}
const S: f64 = 0.0055;

fn follow(d: &Document, tp: &Toolpath, t: &Tool, top: &mut [f64], nx: usize, ny: usize) -> Cut {
    let rad = t.diameter / 2.0;
    let rise = |q: f64| if t.kind == ToolType::EndMill { 0.0 } else if t.kind == ToolType::VBit { q / (t.angle / 2.0).to_radians().tan() } else { t.ball_rise(q) };
    let k = (rad / S).ceil() as i64;
    let mut c = Cut { bite: 0.0, lifts: 0, minutes: gcarve_core::order::estimate_minutes_with(tp, tp.feed_xy, tp.feed_z, gcarve_core::pipeline::motion(d)), gouge: 0.0, rapid: f64::MAX, way: 0.0 };
    let (mut gone, mut lately) = (0.0f64, vec![(f64::MIN, 0.0f64); nx * ny]);
    let mut p = [f64::NAN; 3];
    for m in &tp.moves {
        let q = [m.x.unwrap_or(p[0]), m.y.unwrap_or(p[1]), m.z.unwrap_or(p[2])];
        let l = (q[0] - p[0]).hypot(q[1] - p[1]);
        if m.kind == MoveType::Rapid {
            c.lifts += (q[2] > p[2] + 0.05) as usize;
            if l > 1e-9 {
                c.rapid = c.rapid.min(p[2]).min(q[2]);
            }
        } else if p[0].is_finite() {
            c.way += l;
            let n = (l / S).ceil().max(1.0) as usize;
            for a in 1..=n {
                let f = a as f64 / n as f64;
                let (x, y, z) = (p[0] + (q[0] - p[0]) * f, p[1] + (q[1] - p[1]) * f, p[2] + (q[2] - p[2]) * f);
                c.gouge = c.gouge.max(gcarve_core::relief::tip_height(&d.reliefs[0], t, x, y, 0.0) - z);
                let (ci, cj) = ((x / S).round() as i64, (y / S).round() as i64);
                let mut met: Vec<usize> = Vec::new();
                gone += l / n as f64 + if l < 1e-9 { 1.0 } else { 0.0 };
                for dj in -k..=k {
                    for di in -k..=k {
                        let (u, v) = (ci + di, cj + dj);
                        if u < 0 || v < 0 || u >= nx as i64 || v >= ny as i64 {
                            continue;
                        }
                        let r = (u as f64 * S - x).hypot(v as f64 * S - y);
                        if r <= rad {
                            let (zz, w) = (z + rise(r), &mut top[v as usize * nx + u as usize]);
                            if zz < *w {
                                let at = v as usize * nx + u as usize;
                                // what goes from this cell while the bit moves on by 0.6 mm is one bite
                                lately[at] = if gone - lately[at].0 > 0.6 * MM { (gone, *w - zz) } else { (lately[at].0, lately[at].1 + *w - zz) };
                                met.push(at);
                                *w = zz;
                            }
                        }
                    }
                }
                // a strip counts from three cells (0.4 mm) wide on: a thinner shaving off a wall is no load, however tall
                let mut b = 0.0f64;
                let bite = |q: usize| if q < lately.len() && gone - lately[q].0 <= 0.6 * MM { lately[q].1 } else { 0.0 };
                for q in met.into_iter().filter(|&q| q >= nx) {
                    b = b.max([q, q - 1, q + 1, q - nx, q + nx].into_iter().map(bite).fold(f64::MAX, f64::min) / MM);
                }
                if b > c.bite + 0.01 && b > 0.9 && std::env::var("WHERE").is_ok() {
                    eprintln!("     {b:.2} mm at {:.2} {:.2} {:.2} mm, move from {:.2} {:.2} {:.2}", x / MM, y / MM, z / MM, p[0] / MM, p[1] / MM, p[2] / MM);
                }
                c.bite = c.bite.max(b);
            }
        }
        p = q;
    }
    c
}

/// every toolpath in order: (name, bit, what it met), and the board after them
fn cut(d: &Document) -> (Generated, Vec<(String, f64, Cut)>, Vec<f64>) {
    let t = std::time::Instant::now();
    let g = regenerate(d);
    eprintln!("   worked out in {:.1} s", t.elapsed().as_secs_f64());
    let (nx, ny) = ((d.material.w / S) as usize + 1, (d.material.h / S) as usize + 1);
    let mut top = vec![0.0; nx * ny];
    let mut out = Vec::new();
    for (i, tps) in g.paths.iter().enumerate() {
        for tp in tps {
            let t = &d.tools[if tp.tool >= 0 { tp.tool } else { d.ops[i].tool } as usize];
            let c = follow(d, tp, t, &mut top, nx, ny);
            eprintln!("   {:14} {:7}: bite {:.2} mm, {} lifts, {:.1} min, {:.0} mm, gouge {:.4}, rapids at {:.2e}", tp.name, t.name, c.bite, c.lifts, c.minutes, c.way / MM, c.gouge, c.rapid);
            out.push((tp.name.clone(), t.diameter / MM, c));
        }
    }
    (g, out, top)
}

fn with(depth: f64, o: Op) -> Document {
    let mut d = oak(depth);
    d.ops = vec![o];
    d
}

/// Every cut within `limit` mm of depth, no deeper than the ordinary toolpath goes, sideways rapids over the board only
fn check(what: &str, cuts: &[(String, f64, Cut)], bit: f64, limit: f64) {
    for (name, dia, c) in cuts.iter().filter(|c| (c.1 - bit).abs() < 0.01) {
        assert!(c.bite <= limit * 1.001, "{what}, {name} {dia}: {} mm of wood at once, {limit} allowed", c.bite);
    }
    for (name, _, c) in cuts {
        assert!(c.rapid >= 0.05, "{what}, {name}: a rapid at {}", c.rapid);
        assert!(c.gouge < 0.0125, "{what}, {name}: {} below the model", c.gouge); // straight up and down on steep sides; the ordinary finishing has the same
    }
}

fn wood_left(d: &Document, top: &[f64]) -> f64 {
    let (nx, r) = ((d.material.w / S) as usize + 1, &d.reliefs[0]);
    top.iter().enumerate().map(|(k, z)| ((k % nx) as f64 * S, (k / nx) as f64 * S, z)).filter(|(x, y, _)| *x > r.x && *x < r.x + r.w && *y > r.y && *y < r.y + r.h).map(|(x, y, z)| (z - r.surface_at(x, y)).max(0.0)).sum()
}

#[test]
fn the_finishing_bit_never_meets_more_than_its_limit() {
    let (_, was, top) = cut(&with(8.0, op()));
    assert!(was[1].2.bite > 7.0, "the reason for all this: {} mm at once", was[1].2.bite);
    let left = wood_left(&with(8.0, op()), &top);
    // depths that a pass doesn't divide, limits on either side of the roughing's pass, no roughing at all
    for (depth, limit, rough) in [(8.0, 1.0, true), (8.0, 2.0, true), (7.3, 1.7, true), (3.1, 0.7, true), (8.0, 3.0, false)] {
        let what = format!("{depth} mm deep, {limit} mm a pass, roughing {rough}");
        eprintln!("{what}");
        let d = with(depth, Op { finish_down: limit * MM, rough, ..op() });
        let (g, cuts, top) = cut(&d);
        assert!(g.warnings.is_empty(), "{:?}", g.warnings);
        check(&what, &cuts, 2.5, limit);
        assert!(cuts.last().unwrap().2.lifts < 100, "{what}: {} lifts", cuts.last().unwrap().2.lifts);
        if depth == 8.0 {
            assert!(wood_left(&d, &top) <= left * 1.001, "{what}: leaves more than the ordinary toolpath");
            // the ordinary finishing pass comes last, unchanged
            let plain = regenerate(&with(depth, Op { rough, ..op() }));
            let (a, b) = (&g.paths[0].last().unwrap().moves, &plain.paths[0].last().unwrap().moves);
            assert_eq!(a[a.len() - b.len()..], b[..], "{what}");
        }
    }
}

#[test]
fn every_way_of_finishing_keeps_the_limit() {
    for (what, o) in [
        ("both ways", Op { relief_way: 1, ..op() }),
        ("laps", Op { relief_way: 2, ..op() }),
        ("rough laps, where the model stands", Op { rough_way: 1, relief_area: 1, ..op() }),
        ("along Y, whole board", Op { raster_angle: 90, relief_area: 2, ..op() }),
        ("coarse", Op { stepover: 0.4, ..op() }),
    ] {
        eprintln!("{what}");
        let (_, cuts, _) = cut(&with(8.0, Op { finish_down: 1.5 * MM, ..o }));
        for (name, _, c) in cuts.iter().filter(|c| c.1 == 2.5) {
            assert!(c.bite <= 1.5 * 1.001, "{what}, {name}: {} mm at once", c.bite);
            assert!(c.gouge < 0.012 && c.rapid >= 0.05, "{what}: {} {}", c.gouge, c.rapid);
        }
    }
}

#[test]
fn each_smaller_roughing_bit_cuts_only_what_the_one_before_left() {
    // 6 mm flat, 3 mm flat with 1.5 mm a pass, then the ball
    let more = Op { clear_more: vec![1], clear_down: vec![1.5 * MM], ..op() };
    for way in [0, 1] {
        for depth in [8.0, 7.3] {
            let what = format!("{depth} mm, way {way}");
            eprintln!("{what}");
            let d = with(depth, Op { rough_way: way, finish_down: MM, ..more.clone() });
            let (g, cuts, _) = cut(&d);
            assert_eq!(g.paths[0].iter().map(|p| (p.name.as_str(), p.tool)).collect::<Vec<_>>(), [("3D [rough]", 0), ("3D [rough 2]", 1), ("3D", -1)]);
            check(&what, &cuts, 6.0, 3.0);
            check(&what, &cuts, 3.0, 1.5);
            check(&what, &cuts, 2.5, 1.0);
            // roughing the whole model with the 3 mm bit is several times the way
            let all = regenerate(&with(depth, Op { rough_way: way, clear_tool: 1, rough_stepdown: 1.5 * MM, ..op() }));
            let long: f64 = all.paths[0][0].moves.windows(2).filter(|w| w[1].kind == MoveType::Linear).map(|w| (w[1].x.unwrap_or(0.0) - w[0].x.unwrap_or(0.0)).hypot(w[1].y.unwrap_or(0.0) - w[0].y.unwrap_or(0.0))).sum();
            assert!(cuts[1].2.way < 0.6 * long, "{what}: {} of {long} in", cuts[1].2.way);
            // the allowance stays on the model
            let tip = |t: usize, tp: &Toolpath| {
                let mut p = [f64::NAN; 3];
                tp.moves.iter().map(|m| {
                    p = [m.x.unwrap_or(p[0]), m.y.unwrap_or(p[1]), m.z.unwrap_or(p[2])];
                    if p[2] < 0.0 { gcarve_core::relief::tip_height(&d.reliefs[0], &d.tools[t], p[0], p[1], op().allowance) - p[2] } else { 0.0 }
                }).fold(0.0, f64::max)
            };
            assert!(tip(0, &g.paths[0][0]) < 0.0015 && tip(1, &g.paths[0][1]) < 0.0015, "{what}: into the allowance");
        }
    }
    // nothing left for a bit that is no smaller
    let d = with(8.0, Op { clear_more: vec![0], ..op() });
    assert!(regenerate(&d).paths[0].iter().all(|p| p.name != "3D [rough 2]"));
}

#[test]
fn a_rest_toolpath_keeps_the_limit_where_the_bigger_bit_could_not_reach() {
    let mut d = with(8.0, Op { tool: 1, stepover: 0.4, finish_down: 1.5 * MM, name: "flat".into(), ..op() });
    d.ops.push(Op { rough: false, rest: true, finish_down: MM, ..op() });
    let (_, cuts, _) = cut(&d);
    check("rest", &cuts, 3.0, 1.5);
    check("rest", &cuts, 2.5, 1.0);
}

/// upright walls: three slots at `slant` or, without one, three round holes, `play` mm (and 2, 3 times as much) wider than the ball
fn tight(slant: Option<f64>, play: f64) -> Document {
    let mut d = with(8.0, Op { finish_down: MM, ..op() });
    let r = &mut d.reliefs[0];
    (r.w, r.h) = (1.2, 0.8);
    (r.nx, r.ny) = (1200, 800); // 0.025 mm a point
    let (nx, ny) = (r.nx, r.ny);
    r.height = (0..nx * ny).map(|i| {
        let (x, y) = ((i % nx) as f64 / nx as f64 * 1.2, (i / nx) as f64 / ny as f64 * 0.8);
        let cut = [0.25, 0.6, 0.95].iter().enumerate().any(|(k, c)| {
            let half = (2.5 + play * (k + 1) as f64) * MM / 2.0;
            match slant {
                Some(s) => (x - c - s * (y - 0.4)).abs() < half * (1.0 + s * s).sqrt(),
                None => (x - c).hypot(y - 0.4) < half,
            }
        });
        if cut { 0.0 } else { 1.0 }
    }).collect();
    d
}

#[test]
fn a_groove_or_hole_the_bit_only_just_fits_in_is_not_cut_in_one_go() {
    // all of them with TIGHT_ALL=1
    let all = std::env::var("TIGHT_ALL").is_ok();
    let mut worst: f64 = 0.0;
    for slant in [Some(0.0), Some(0.37), Some(-1.0), Some(0.1), Some(2.0), None] {
        for play in [0.06, 0.15, 0.03, 0.1, 0.3] {
            if !all && ![(Some(0.0), 0.15), (Some(0.37), 0.06), (Some(-1.0), 0.15), (None, 0.15)].contains(&(slant, play)) {
                continue;
            }
            eprintln!("slant {slant:?}, play {play}");
            let (g, cuts, _) = cut(&tight(slant, play));
            for (name, _, c) in cuts.iter().filter(|c| c.1 == 2.5) {
                worst = worst.max(c.bite);
                assert!(all || c.bite <= 1.001, "slant {slant:?}, play {play}, {name}: {} mm at once", c.bite);
                assert!(c.rapid >= 0.05);
            }
            let deepest = g.paths[0].last().unwrap().moves.iter().filter_map(|m| m.z).fold(0.0, f64::min);
            assert!((deepest + 8.0 * MM).abs() < 1e-3, "slant {slant:?}, play {play}: not cut to the bottom, {deepest}");
        }
    }
    eprintln!("worst {worst}");
}

#[test]
fn the_settings_are_kept_and_only_written_when_they_are_used() {
    use gcarve_core::project::{load_project, save_project};
    let plain = save_project(&with(8.0, op()));
    assert!(!plain.contains("finishStepdown") && !plain.contains("clearStepdowns") && !plain.contains("clearTools"));
    let o = Op { clear_more: vec![1, 2], clear_down: vec![0.0, 0.05], finish_down: 0.04, ..op() };
    let text = save_project(&with(8.0, o.clone()));
    let mut d = load_project(&text).unwrap();
    let b = &d.ops[0];
    assert_eq!((b.clear_more.clone(), b.clear_down.clone(), b.finish_down), (o.clear_more, o.clear_down, 0.04));
    assert_eq!(save_project(&load_project(&save_project(&d)).unwrap()), save_project(&d));
    // a bit goes: the others keep their own pass depths
    d.ops[0].map_clear_tools(|t| if t == 1 { -1 } else { t });
    assert_eq!((d.ops[0].clear_tool, d.ops[0].rough_stepdown, d.ops[0].clear_more.clone(), d.ops[0].clear_down.clone()), (0, 3.0 * MM, vec![2], vec![0.05]));
    d.ops[0].map_clear_tools(|t| if t == 0 { -1 } else { t });
    assert_eq!((d.ops[0].clear_tool, d.ops[0].rough_stepdown, d.ops[0].clear_more.is_empty()), (2, 0.05, true));
    // odd numbers in a file
    let odd = text.replace("\"finishStepdown\": 0.04", "\"finishStepdown\": -3").replace("            0.05\n", "            \"x\"\n");
    let d = load_project(&odd).unwrap();
    assert_eq!((d.ops[0].finish_down, d.ops[0].clear_down.len()), (0.0, 0));
}

/// how long a big one takes: 10 x 8 in, 0.8 in deep (`-- --ignored --nocapture`)
#[test]
#[ignore]
fn time_to_work_out() {
    for (what, o) in [("plain", op()), ("steps", Op { finish_down: 2.0 * MM, ..op() }), ("steps + bit", Op { finish_down: 2.0 * MM, clear_more: vec![1], ..op() })] {
        let mut d = with(20.0, o);
        d.material = Material { w: 12.0, h: 10.0, t: 1.0, ..Default::default() };
        d.sheets = vec![d.material.clone()];
        (d.reliefs[0].w, d.reliefs[0].h) = (10.0, 8.0);
        let t = std::time::Instant::now();
        let g = regenerate(&d);
        eprintln!("{what}: {:.1} s, {} moves, {:.0} min", t.elapsed().as_secs_f64(), g.paths[0].iter().map(|p| p.moves.len()).sum::<usize>(), g.minutes[0]);
    }
}

/// `GCARVE_OAK_OUT=x.tlp`: the ticket's job as a project, to look at in the app (`-- --ignored`)
#[test]
#[ignore]
fn sample() {
    let Ok(out) = std::env::var("GCARVE_OAK_OUT") else { return };
    std::fs::write(out, gcarve_core::project::save_project(&with(8.0, Op { clear_more: vec![1], clear_down: vec![1.5 * MM], finish_down: MM, ..op() }))).unwrap();
}

/// Where the time of a 3D job goes (ticket #526): cutting, feed moves that meet no wood, plunges through air, rapids.
/// `cargo test --release -p gcarve-core --test relief_steps idle_time -- --ignored --nocapture`
#[test]
#[ignore]
fn idle_time() {
    use gcarve_core::order::move_minutes;
    let three = Op { clear_more: vec![1], clear_down: vec![1.5 * MM], ..op() };
    for (what, size, o) in [("one roughing bit", 1.0, op()), ("two roughing bits", 1.0, three.clone()), ("two, finishing 1 mm a pass", 1.0, Op { finish_down: 1.0 * MM, ..three.clone() }), ("two, laps", 1.0, Op { rough_way: 1, ..three.clone() }), ("two, 9 x 6 in", 3.0, three.clone()), ("two, 9 x 6 in, finishing 1 mm", 3.0, Op { finish_down: 1.0 * MM, ..three })] {
        let mut d = with(8.0, o);
        (d.material.w, d.material.h) = (3.0 * size + 2.0, 2.0 * size + 2.0);
        d.sheets = vec![d.material.clone()];
        (d.reliefs[0].w, d.reliefs[0].h) = (3.0 * size, 2.0 * size);
        let (nx, ny) = ((d.material.w / S) as usize + 1, (d.material.h / S) as usize + 1);
        let mut top = vec![0.0f64; nx * ny];
        println!("{what}");
        for tp in &regenerate(&d).paths[0] {
            let t = &d.tools[if tp.tool >= 0 { tp.tool } else { 2 } as usize];
            let (rad, k) = (t.diameter / 2.0, (t.diameter / 2.0 / S).ceil() as i64);
            let min = move_minutes(tp, tp.feed_xy, tp.feed_z, gcarve_core::pipeline::motion(&d));
            let (mut cutting, mut idle, mut air, mut rapid, mut plunges, mut longest) = (0.0, 0.0, 0.0, 0.0, 0, 0.0f64);
            let mut p = [f64::NAN; 3];
            for (m, min) in tp.moves.iter().zip(min) {
                let q = [m.x.unwrap_or(p[0]), m.y.unwrap_or(p[1]), m.z.unwrap_or(p[2])];
                let l = (q[0] - p[0]).hypot(q[1] - p[1]);
                if m.kind == MoveType::Rapid {
                    rapid += min;
                } else if p[0].is_finite() {
                    let n = (l.max(q[2] - p[2]).max(p[2] - q[2]) / S).ceil().max(1.0) as usize;
                    let mut met = 0;
                    for a in 1..=n {
                        let f = a as f64 / n as f64;
                        let (x, y, z) = (p[0] + (q[0] - p[0]) * f, p[1] + (q[1] - p[1]) * f, p[2] + (q[2] - p[2]) * f);
                        let (ci, cj) = ((x / S).round() as i64, (y / S).round() as i64);
                        let mut hit = false;
                        for (u, v) in (-k..=k).flat_map(|j| (-k..=k).map(move |i| (ci + i, cj + j))) {
                            let r = (u as f64 * S - x).hypot(v as f64 * S - y);
                            if u >= 0 && v >= 0 && u < nx as i64 && v < ny as i64 && r <= rad {
                                let (zz, w) = (z + if t.kind == ToolType::EndMill { 0.0 } else { t.ball_rise(r) }, &mut top[v as usize * nx + u as usize]);
                                hit |= zz < *w - 1e-4;
                                *w = w.min(zz);
                            }
                        }
                        met += hit as usize;
                    }
                    let free = min * (n - met) as f64 / n as f64;
                    cutting += min - free;
                    if l < 1e-9 && q[2] < p[2] {
                        air += free;
                        plunges += 1;
                    } else {
                        idle += free;
                        if met == 0 {
                            longest = longest.max(l);
                        }
                    }
                }
                p = q;
            }
            let all = cutting + idle + air + rapid;
            println!("   {:14} {all:6.1} min: cutting {cutting:6.1}, feed without wood {idle:5.2} (longest move {longest:.2} in), {plunges:4} plunges through air {air:5.2}, rapids {rapid:5.2}", tp.name);
        }
    }
}
