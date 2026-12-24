//! Code review 2026-12-23: each test is a fault found then in the toolpaths. `floor_at` measures what the bit really
//! cuts, from the moves alone.
use gcarve_core::cam::{array_copies, generate, tile_jobs};
use gcarve_core::document::{Entry, Material, Op, OpType, Side, Tool};
use gcarve_core::geom::{make_ellipse, make_polyline, make_rect, pt, Contour, Pt};
use std::f64::consts::PI;
use gcarve_core::{Job, MoveType, Toolpath};

fn mill() -> Tool {
    Tool { name: "1/4".into(), diameter: 0.25, stepdown: 0.25, feed_xy: 100.0, feed_z: 30.0, ..Default::default() }
}
fn board() -> Material {
    Material { w: 48.0, h: 48.0, t: 0.75, ..Default::default() }
}
fn circle(x: f64, y: f64, r: f64) -> Contour {
    make_ellipse(x, y, r, r)
}
type Seg = ([f64; 3], [f64; 3], bool);
/// (from, to, rapid) of every move
fn segs(paths: &[Toolpath]) -> Vec<Seg> {
    let mut p = [0.0, 0.0, 1.0];
    let mut out = Vec::new();
    for m in paths.iter().flat_map(|t| &t.moves) {
        assert!(matches!(m.kind, MoveType::Rapid | MoveType::Linear));
        let q = [m.x.unwrap_or(p[0]), m.y.unwrap_or(p[1]), m.z.unwrap_or(p[2])];
        out.push((p, q, m.kind == MoveType::Rapid));
        p = q;
    }
    out
}
/// The deepest a flat bit of radius `r` cuts at (x, y): 0 = untouched.
fn floor_at(s: &[Seg], r: f64, x: f64, y: f64) -> f64 {
    let mut z = 0.0f64;
    for (a, b, _) in s {
        if a[2].min(b[2]) >= z || a[0].min(b[0]) > x + r || a[0].max(b[0]) < x - r || a[1].min(b[1]) > y + r || a[1].max(b[1]) < y - r {
            continue;
        }
        let n = (((b[0] - a[0]).hypot(b[1] - a[1]) / 0.01).ceil() as usize).max(1);
        // the closest point of the segment, and the stretch round it
        for k in 0..=n {
            let t = k as f64 / n as f64;
            let p = [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t];
            if (p[0] - x).hypot(p[1] - y) <= r {
                z = z.min(p[2]);
            }
        }
    }
    z
}
fn run(op: Op, shapes: &[Contour]) -> (Vec<Toolpath>, Vec<String>) {
    let r = generate(&op, &mill(), shapes, &board(), None);
    (r.paths, r.warnings)
}

#[test]
fn a_pocket_never_cuts_through_a_thin_wall_to_the_next() {
    let shapes = [make_rect(1.0, 1.0, 13.0, 13.0), make_rect(13.25, 1.0, 25.25, 13.0)];
    for (raster, entry) in [(false, Entry::Plunge), (true, Entry::Plunge), (false, Entry::Ramp)] {
        for climb in [true, false] {
            let op = Op { kind: OpType::Pocket, depth: 0.5, stepover: 0.4, raster, entry, climb, ..Default::default() };
            let s = segs(&run(op, &shapes).0);
            for k in 0..240 {
                let y = 1.0 + 0.05 * k as f64 + 0.02;
                assert_eq!(floor_at(&s, 0.124, 13.125, y), 0.0, "raster {raster} climb {climb}: the wall is cut at y {y}");
            }
        }
    }
}

#[test]
fn adaptive_leaves_islands_and_cuts_small_holes() {
    let op = Op { kind: OpType::Pocket, depth: 0.25, stepover: 0.12, adaptive: true, ..Default::default() };
    // rings within rings: 4 to 3 is cut, 3 to 2 stands, 2 to 1 is cut, the middle stands
    let s = segs(&run(op.clone(), &[circle(8.0, 8.0, 4.0), circle(8.0, 8.0, 3.0), circle(8.0, 8.0, 2.0), circle(8.0, 8.0, 1.0)]).0);
    for (d, cut) in [(3.5, true), (2.5, false), (1.5, true), (0.5, false), (0.0, false)] {
        for a in 0..12 {
            let a = a as f64 * PI / 6.0;
            let z = floor_at(&s, 0.125, 8.0 + d * a.cos(), 8.0 + d * a.sin());
            assert!((z + if cut { 0.25 } else { 0.0 }).abs() < 1e-6, "{d} from the middle: {z}");
        }
    }
    // a hole hardly wider than the bit beside a big pocket
    let s = segs(&run(op, &[make_rect(1.0, 1.0, 4.0, 3.0), circle(8.0, 2.0, 0.15)]).0);
    for (x, y) in [(8.0, 2.0), (8.13, 2.0), (8.0, 1.87), (7.87, 2.0)] {
        assert!((floor_at(&s, 0.125, x, y) + 0.25).abs() < 1e-6, "the small hole is not cut at {x} {y}");
    }
}

#[test]
fn a_lead_in_never_cuts_into_the_part() {
    // a disc with a half inch slot, 3 deep, open at the top: the longest straight run is the slot's wall
    let mut p: Vec<Pt> = (0..=60).map(|k| PI / 2.0 + 0.0835 + (2.0 * PI - 0.167) * k as f64 / 60.0).map(|a| pt(8.0 + 3.0 * a.cos(), 8.0 + 3.0 * a.sin())).collect();
    p.push(pt(8.25, 8.0));
    p.insert(0, pt(7.75, 8.0));
    let disc = make_polyline(&p, true);
    for climb in [true, false] {
        let op = Op { kind: OpType::Profile, side: Side::Outside, depth: 0.75, ramp_in: 0.5, climb, ..Default::default() };
        let s = segs(&run(op, std::slice::from_ref(&disc)).0);
        for k in 0..28 {
            let y = 8.05 + 0.1 * k as f64;
            for x in [7.75 - 0.01, 8.25 + 0.01] {
                assert_eq!(floor_at(&s, 0.124, x, y), 0.0, "climb {climb}: the part is cut at {x} {y}");
            }
        }
        // two parts side by side, closer than the lead
        let op = Op { kind: OpType::Profile, side: Side::Outside, depth: 0.75, ramp_in: 0.5, climb, ..Default::default() };
        let s = segs(&run(op, &[make_rect(1.0, 1.0, 5.0, 9.0), make_rect(5.3, 1.0, 9.3, 9.0)]).0);
        for k in 0..78 {
            let y = 1.1 + 0.1 * k as f64;
            for x in [4.98, 5.32, 1.02, 9.28] {
                assert_eq!(floor_at(&s, 0.124, x, y), 0.0, "climb {climb}: a part is cut at {x} {y}");
            }
        }
    }
    // with room there is still a lead
    let op = Op { kind: OpType::Profile, side: Side::Outside, depth: 0.25, ramp_in: 0.5, ..Default::default() };
    let (_, w) = run(op, &[make_rect(4.0, 4.0, 9.0, 9.0)]);
    assert!(w.iter().all(|w| !w.contains("lead-in")), "{w:?}");
}

/// The skin laps free the parts: holes first, whatever order they were drawn in, and after every copy of an array.
#[test]
fn the_onion_skin_goes_from_the_holes_first() {
    let op = Op { kind: OpType::Profile, name: "P".into(), side: Side::Outside, depth: 0.75, skin: 0.02, tabs: false, array_rows: 1, array_cols: 2, array_dx: 10.0, ..Default::default() };
    let mut paths = run(op.clone(), &[make_rect(2.0, 2.0, 8.0, 8.0), circle(5.0, 5.0, 1.0)]).0;
    array_copies(&op, &mut paths);
    let full: Vec<(f64, f64)> = segs(&paths).iter().filter(|s| s.1[2] <= -0.749 && s.0[2] > -0.74).map(|s| (s.1[0], s.1[1])).collect();
    let hole = |p: &(f64, f64)| (p.0 % 10.0 - 5.0).hypot(p.1 - 5.0) < 1.5;
    assert_eq!(full.len(), 4, "{full:?}");
    assert!(hole(&full[0]) && !hole(&full[1]) && hole(&full[2]) && !hole(&full[3]), "{full:?}");
    let last_held = segs(&paths).iter().rposition(|s| (s.1[2] + 0.73).abs() < 1e-6).unwrap();
    let first_full = segs(&paths).iter().position(|s| s.1[2] <= -0.749).unwrap();
    assert!(first_full > last_held, "a part comes free before the next copy is cut");
}

#[test]
fn a_tab_over_the_start_of_the_cut_is_a_whole_tab() {
    let sq = [make_rect(2.0, 2.0, 12.0, 12.0)];
    for (tab_ramped, climb) in [(false, false), (false, true), (true, false), (true, true)] {
        let op = Op { kind: OpType::Profile, side: Side::Outside, depth: 0.75, tabs: true, tab_at_start: true, tab_count: 4, tab_width: 0.25, tab_height: 0.125, tab_ramped, climb, entry: Entry::Plunge, ..Default::default() };
        let paths = run(op, &sq).0;
        let s = segs(&paths);
        // along the bit's centre line, once round: how much of it stands as a tab
        let mut tab: f64 = 0.0;
        let mut low = 0.0;
        for k in 0..4100 {
            let d = k as f64 * 0.01;
            let (e, f) = (d % 10.25, (d / 10.25) as usize);
            let (x, y) = [(1.875 + e, 1.875), (12.125, 1.875 + e), (12.125 - e, 12.125), (1.875, 12.125 - e)][f.min(3)];
            let z = floor_at(&s, 0.006, x, y);
            if z > -0.749 { tab += 0.01 } else { low += 0.01 }
            if e < 0.15 || e > 10.1 {
                continue; // the bit goes round the corner on an arc
            }
            assert!(z < -0.6 + 1e-6, "ramped {tab_ramped} climb {climb}: not cut at {x} {y}: {z}");
        }
        // four tabs of 0.25 + the bit's width, 3D ones with a ramp (0.125) either side
        let want = 4.0 * (0.5 + if tab_ramped { 0.25 } else { 0.0 });
        let corners = 4.0 * 0.15 + 0.15; // a tab on a corner reads longer there
        assert!((tab - want).abs() < corners, "ramped {tab_ramped} climb {climb}: {tab} in of tabs, {want} wanted ({low} cut through)");
    }
}

/// With a lead-in the lap starts out in the waste: tabs belong on the part's edge.
#[test]
fn no_tab_sits_on_the_lead() {
    for tab_at_start in [true, false] {
        let op = Op { kind: OpType::Profile, side: Side::Outside, depth: 0.75, tabs: true, tab_at_start, tab_count: 4, tab_width: 0.25, tab_height: 0.125, ramp_in: 0.5, entry: Entry::Plunge, ..Default::default() };
        let s = segs(&run(op, &[make_rect(2.0, 2.0, 12.0, 12.0)]).0);
        // cutting at tab height: only along the square's edge
        let mut n = 0;
        for (a, b, _) in s.iter().filter(|s| (s.0[2] + 0.625).abs() < 1e-6 && (s.1[2] + 0.625).abs() < 1e-6 && !s.2) {
            let off = |p: &[f64; 3]| (p[0] - 7.0).abs().max((p[1] - 7.0).abs()) - 5.125;
            assert!(off(a).max(off(b)) < 1e-3, "at start {tab_at_start}: a tab out in the waste {a:?} {b:?}");
            n += 1;
        }
        assert!(n >= 4, "at start {tab_at_start}: {n}");
    }
}

#[test]
fn a_moulding_round_a_frame_has_four_true_corners() {
    // a section 2 wide, deep on its inner half
    let rail = make_rect(4.0, 4.0, 14.0, 12.0);
    let section = make_polyline(&[pt(20.0, 20.0), pt(21.0, 20.0), pt(21.0, 19.7), pt(22.0, 19.7)], false);
    let op = Op { kind: OpType::Flute, depth: 0.3, stepover: 0.4, section: 7, ..Default::default() };
    let (paths, w) = run(op, &[rail, section]);
    let s = segs(&paths);
    assert!(!s.is_empty(), "{w:?}");
    // the four corners are alike: the same depth at the same place in each, inside and outside the rail
    for i in 0..100 {
        let (dx, dy) = ((i % 10) as f64 * 0.2 - 0.95, (i / 10) as f64 * 0.2 - 0.95);
        let at = |cx: f64, cy: f64, ix: f64, iy: f64| floor_at(&s, 0.125, cx + ix * dx, cy + iy * dy);
        let z = [at(4.0, 4.0, 1.0, 1.0), at(14.0, 4.0, -1.0, 1.0), at(14.0, 12.0, -1.0, -1.0), at(4.0, 12.0, 1.0, -1.0)];
        assert!(z.iter().all(|v| (v - z[1]).abs() < 0.02), "{dx} {dy} from the corners: {z:?}");
    }
}

#[test]
fn tiles_keep_the_cuts_along_the_boards_ends() {
    let op = Op { kind: OpType::Profile, side: Side::Outside, depth: 0.75, tabs: false, ..Default::default() };
    let m = Material { w: 96.0, h: 24.0, t: 0.75, ..Default::default() };
    let r = generate(&op, &mill(), &[make_rect(0.0, 2.0, 96.0, 22.0)], &m, None);
    let jobs = [Job { filename: "a".into(), toolpaths: r.paths, ..Default::default() }];
    let tiles = tile_jobs(&jobs, true, 48.0, 0.0, 96.0);
    assert_eq!(tiles.len(), 2);
    for (t, x) in tiles.iter().zip([-0.125, 48.125]) {
        let s = segs(&t.toolpaths);
        assert!((floor_at(&s, 0.01, x, 12.0) + 0.75).abs() < 1e-6, "{}: the end cut at {x} is gone", t.filename);
    }
}

#[test]
fn a_pocket_with_a_wide_stepover_leaves_nothing_standing() {
    for stepover in [0.6, 0.75, 0.9, 1.0] {
        for sz in [1.5, 2.0, 2.7, 3.1] {
            let op = Op { kind: OpType::Pocket, depth: 0.25, stepover, ..Default::default() };
            let shapes = [make_rect(1.0, 1.0, 1.0 + sz, 1.0 + sz), make_rect(6.0, 1.0, 6.0 + sz, 2.3)];
            let s = segs(&run(op, &shapes).0);
            for (x0, w, h) in [(1.0, sz, sz), (6.0, sz, 1.3)] {
                let (nx, ny) = ((w / 0.05) as usize, (h / 0.05) as usize);
                for k in 0..nx * ny {
                    let (x, y) = (x0 + 0.05 * (k % nx) as f64 + 0.025, 1.0 + 0.05 * (k / nx) as f64 + 0.025);
                    let corner = (x - x0).min(x0 + w - x).max((y - 1.0).min(1.0 + h - y)) < 0.05; // the bit's own radius
                    assert!(corner || floor_at(&s, 0.1251, x, y) < -0.249, "stepover {stepover}, {w} x {h}: wood stands at {x} {y}");
                }
            }
        }
    }
}

#[test]
fn a_bored_hole_is_empty() {
    let op = Op { kind: OpType::Bore, depth: 0.5, ..Default::default() };
    for d in [0.4, 0.75, 1.0, 1.9] {
        let s = segs(&run(op.clone(), &[circle(5.0, 5.0, d / 2.0)]).0);
        for k in 0..20 {
            let r = (d / 2.0 - 0.005) * k as f64 / 19.0;
            assert!((floor_at(&s, 0.1251, 5.0 + r, 5.0) + 0.5).abs() < 1e-6, "{d} in hole: wood stands {r} from the middle");
        }
        let widest = s.iter().filter(|s| s.1[2] < 0.0).map(|s| (s.1[0] - 5.0).hypot(s.1[1] - 5.0)).fold(0.0, f64::max);
        assert!((widest - (d / 2.0 - 0.125)).abs() < 1e-6, "{d}: {widest}");
    }
}
