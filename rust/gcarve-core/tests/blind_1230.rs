//! Blind review of 2026-12-30: in which order things are cut, and tabs, offsets and merged files.
use gcarve_core::cam::{generate, merge_jobs, Op, OpType, Side, Tool};
use gcarve_core::document::Material;
use gcarve_core::geom::{make_rect, Contour};
use gcarve_core::job::{Job, MoveType, Toolpath};
use gcarve_core::postdef::{post_from_vectric_pp, post_jobs};
use std::collections::HashMap;

fn mill(d: f64) -> Tool {
    Tool { name: "Mill".into(), diameter: d, stepdown: 0.25, feed_xy: 100.0, feed_z: 30.0, rpm: 16000, ..Default::default() }
}

/// The deepest single bite of a bit of radius `r` at its middle, into what still stands there (every move clears the whole
/// width of the bit; 18 x 12 in in cells of 0.03).
fn worst_bite(paths: &[Toolpath], r: f64) -> f64 {
    let (cell, nx) = (0.03, 600i32);
    let mut top = vec![0.0f64; (nx * 400) as usize];
    let k = ((r - cell) / cell) as i32; // a hair less than the bit
    let disc: Vec<(i32, i32)> = (-k..=k).flat_map(|i| (-k..=k).map(move |j| (i, j))).filter(|(i, j)| i * i + j * j <= k * k).collect();
    let (mut x, mut y, mut z, mut worst) = (0.0f64, 0.0f64, 1.0f64, 0.0f64);
    for mv in paths.iter().flat_map(|t| &t.moves) {
        let (tx, ty, tz) = (mv.x.unwrap_or(x), mv.y.unwrap_or(y), mv.z.unwrap_or(z));
        if mv.kind != MoveType::Rapid && tz < -1e-6 {
            let n = ((tx - x).hypot(ty - y) / cell).ceil().max(1.0) as usize;
            for q in 0..=n {
                let t = q as f64 / n as f64;
                let (cx, cy, pz) = (((x + (tx - x) * t) / cell).round() as i32, ((y + (ty - y) * t) / cell).round() as i32, z + (tz - z) * t);
                worst = worst.max(top[(cy * nx + cx) as usize] - pz);
                for (i, j) in &disc {
                    let c = &mut top[((cy + j) * nx + cx + i) as usize];
                    *c = c.min(pz);
                }
            }
        }
        (x, y, z) = (tx, ty, tz);
    }
    worst
}

/// Pockets of every sort (borders with panels, rows of shapes, rings, raster, several bits and passes): sorted for a shorter
/// way, no stretch is cut before the pass above it. BLIND_N=5000 for a long run.
#[test]
fn a_pocket_never_skips_a_pass() {
    // the measure sees a skipped pass
    let one = |z: f64| vec![gcarve_core::job::Move::rapid(Some(1.0), Some(1.0), Some(0.2)), gcarve_core::job::Move::linear(None, None, Some(z)), gcarve_core::job::Move::linear(Some(3.0), None, None), gcarve_core::job::Move::rapid(None, None, Some(0.2))];
    let two = |a: f64, b: f64| worst_bite(&[Toolpath { moves: [one(a), one(b)].concat(), ..Default::default() }], 0.125);
    assert!((two(-0.25, -0.5) - 0.25).abs() < 1e-9 && (two(-0.5, -0.25) - 0.5).abs() < 1e-9);

    // BLIND_SEED: another set of shapes
    let mut seed = std::env::var("BLIND_SEED").ok().and_then(|v| v.parse().ok()).unwrap_or(7u64);
    let mut rnd = |a: f64, b: f64| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        a + (b - a) * (seed % 10_000) as f64 / 10_000.0
    };
    let cases = std::env::var("BLIND_N").ok().and_then(|v| v.parse().ok()).unwrap_or(300);
    let (mut bad, mut moved) = (Vec::new(), 0);
    for case in 0..cases {
        let (w, h) = (rnd(5.0, 14.0), rnd(3.0, 9.0));
        let frame = |x: f64, y: f64, w: f64, h: f64, rim: f64| [make_rect(x, y, x + w, y + h), make_rect(x + rim, y + rim, x + w - rim, y + h - rim)];
        let mut shapes: Vec<Contour> = Vec::new();
        if case % 4 != 3 {
            shapes.extend(frame(1.0, 1.0, w, h, rnd(0.4, 1.1)));
        }
        // rows of boxes, ellipses and frames inside (or alone)
        let (cols, rows) = (1 + (rnd(0.0, 5.0)) as i32, 1 + (rnd(0.0, 3.0)) as i32);
        let (cw, ch) = ((w - 2.6) / f64::from(cols), (h - 2.4) / f64::from(rows));
        for (i, j) in (0..rows).flat_map(|j| (0..cols).map(move |i| (i, j))) {
            let (x, y) = (2.3 + cw * f64::from(i), 2.2 + ch * f64::from(j));
            let (bw, bh) = (cw * rnd(0.5, 0.95), ch * rnd(0.5, 0.95));
            match rnd(0.0, 3.0) as i32 {
                0 => shapes.push(make_rect(x, y, x + bw, y + bh)),
                1 => shapes.push(gcarve_core::geom::make_ellipse(x + bw / 2.0, y + bh / 2.0, bw / 2.0, bh / 2.0)),
                _ => shapes.extend(frame(x, y, bw, bh, bw.min(bh) * rnd(0.2, 0.4))),
            }
        }
        let turn = case % shapes.len();
        shapes.rotate_left(turn);
        let (dia, passes) = ([0.125, 0.25, 0.375, 0.5][case % 4], 2 + case % 3);
        let entry = if case % 5 == 0 { gcarve_core::cam::Entry::Ramp } else { gcarve_core::cam::Entry::Plunge };
        let op = Op { kind: OpType::Pocket, name: "P".into(), depth: 0.2 * passes as f64, stepdown: 0.2, stepover: rnd(0.2, 0.5), raster: case % 3 == 2, entry, ..Default::default() };
        let run = |keep_order| generate(&Op { keep_order, ..op.clone() }, &Tool { stepdown: 0.2, ..mill(dia) }, &shapes, &Material { w: 17.0, h: 11.5, t: 1.0, ..Default::default() }, None).paths;
        let (planned, sorted) = (run(true), run(false));
        moved += usize::from(planned.iter().zip(&sorted).any(|(a, b)| a.moves != b.moves));
        let (was, bite) = (worst_bite(&planned, dia / 2.0), worst_bite(&sorted, dia / 2.0));
        if bite > was.max(0.2) + 1e-6 {
            bad.push((case, (was * 1000.0).round() / 1000.0, (bite * 1000.0).round() / 1000.0));
        }
    }
    println!("{moved} of {cases} sorted");
    assert!(moved > cases / 10, "{moved} of {cases} were sorted at all");
    assert!(bad.is_empty(), "{} of {cases} took more at once than planned: {:?}", bad.len(), &bad[..bad.len().min(12)]);
}

/// The plan starts with its helix and works outwards: sorted for a shorter way, the helix came last.
#[test]
fn adaptive_clearing_keeps_its_plan() {
    for (w, h, load) in [(4.0, 2.5, 0.12), (6.0, 3.0, 0.2), (5.0, 5.0, 0.3), (8.0, 1.5, 0.12)] {
        let op = Op { kind: OpType::Pocket, name: "A".into(), depth: 0.5, stepdown: 0.25, stepover: load, adaptive: true, ..Default::default() };
        let run = |keep_order| generate(&Op { keep_order, ..op.clone() }, &mill(0.25), &[make_rect(0.5, 0.5, 0.5 + w, 0.5 + h)], &Material { w: 12.0, h: 8.0, t: 0.75, ..Default::default() }, None);
        let (sorted, planned) = (run(false), run(true));
        assert!(sorted.warnings.is_empty() && sorted.paths[0].moves.len() > 100, "{:?}", sorted.warnings);
        assert!(sorted.paths[0].moves == planned.paths[0].moves, "{w} x {h} at {load}: the runs were shuffled");
    }
}

/// "One every 6 in": three tabs in the rough ring, two in the last pass, none in the same place.
#[test]
fn both_rings_of_a_separate_last_pass_have_the_same_tabs() {
    let mut few = Vec::new();
    for k in 0..60 {
        let h = 3.0 + f64::from(k) * 0.025;
        let op = Op { kind: OpType::Profile, name: "Cut".into(), side: Side::Outside, depth: 0.75, stepdown: 0.25, tabs: true, tab_width: 0.5, tab_height: 0.2, tab_spacing: 6.0, allowance: 0.02, ..Default::default() };
        // every other time beside a part whose tab was placed by hand
        let (mut shapes, mut op) = (vec![make_rect(1.0, 1.0, 5.0, 1.0 + h)], op);
        if k % 2 == 1 {
            shapes.push(make_rect(8.0, 1.0, 11.0, 4.0));
            op.tab_points = vec![[9.5, 1.0]];
        }
        let mut r = generate(&op, &mill(0.25), &shapes, &Material { w: 12.0, h: 8.0, t: 0.75, ..Default::default() }, None);
        r.paths.retain(|t| t.moves.iter().filter_map(|m| m.x).all(|x| x < 6.5));
        assert_eq!(r.paths.len(), 1);
        // where the bit runs up at tab height, over the board's bottom: only what BOTH rings leave is a tab
        let cell = 0.05;
        let mut low: HashMap<(i32, i32), f64> = HashMap::new();
        let (mut x, mut y, mut z) = (0.0f64, 0.0f64, 1.0f64);
        for mv in r.paths.iter().flat_map(|t| &t.moves) {
            let (nx, ny, nz) = (mv.x.unwrap_or(x), mv.y.unwrap_or(y), mv.z.unwrap_or(z));
            if mv.kind != MoveType::Rapid {
                let n = ((nx - x).hypot(ny - y) / 0.02).ceil().max(1.0) as usize;
                for i in 0..=n {
                    let t = i as f64 / n as f64;
                    let key = (((x + (nx - x) * t) / cell).round() as i32, ((y + (ny - y) * t) / cell).round() as i32);
                    let e = low.entry(key).or_insert(9.0);
                    *e = e.min(z + (nz - z) * t);
                }
            }
            (x, y, z) = (nx, ny, nz);
        }
        // a tab = ground left standing in every cell across the cut (0.1 either side of the line)
        let holds = low.iter().filter(|(c, z)| **z > -0.6 && (-2..=2).all(|i| (-2..=2).all(|j| low.get(&(c.0 + i, c.1 + j)).is_none_or(|z| *z > -0.6)))).count();
        if holds < 8 {
            few.push((h, holds));
        }
    }
    assert!(few.is_empty(), "parts with hardly a tab left: {few:?}");
}

fn job(name: &str, paths: Vec<Toolpath>) -> Job {
    Job { filename: name.into(), tool: "Mill".into(), rpm: 16000, toolpaths: paths, board: [12.0, 8.0, 0.75], safe_z: 0.8, ..Default::default() }
}

/// Merged files: a finishing lap in one go stood before its roughing; holes still come before the outline that frees the part.
#[test]
fn a_merged_file_roughs_before_it_finishes() {
    let m = Material { w: 12.0, h: 8.0, t: 0.75, ..Default::default() };
    let part = [make_rect(1.0, 1.0, 5.0, 4.0)];
    let cut = |name: &str, offset: f64, stepdown: f64| generate(&Op { kind: OpType::Profile, name: name.into(), side: Side::Outside, depth: 0.75, stepdown, offset, ..Default::default() }, &Tool { stepdown, ..mill(0.25) }, &part, &m, None).paths;
    let hole = generate(&Op { kind: OpType::Profile, name: "Hole".into(), side: Side::Inside, depth: 0.75, stepdown: 0.25, ..Default::default() }, &mill(0.25), &[make_rect(2.0, 2.0, 3.0, 3.0)], &m, None).paths;
    let floor = generate(&Op { kind: OpType::Pocket, name: "Floor".into(), depth: 0.25, stepdown: 0.25, stepover: 0.4, ..Default::default() }, &mill(0.25), &[make_rect(6.0, 1.0, 9.0, 4.0)], &m, None).paths;
    let deeper = generate(&Op { kind: OpType::Pocket, name: "Deeper".into(), depth: 0.5, start_depth: 0.25, stepdown: 0.25, stepover: 0.4, ..Default::default() }, &mill(0.25), &[make_rect(7.0, 2.0, 8.0, 3.0)], &m, None).paths;
    let mut j = [job("01_Mill", [cut("Rough", 0.02, 0.25), cut("Finish", 0.0, 0.75), hole, floor, deeper].concat())];
    merge_jobs(&mut j);
    let names: Vec<&str> = j[0].toolpaths.iter().map(|t| t.name.as_str()).collect();
    let at = |n: &str| names.iter().position(|x| *x == n).unwrap_or_else(|| panic!("{n} in {names:?}"));
    assert!(at("Rough") < at("Finish") && at("Hole") < at("Rough") && at("Floor") < at("Deeper"), "{names:?}");
}

/// Vectric's own Axyz style writes "N40G90G54": the G55 of Job Setup went to the top of the file, and the G54 won.
#[test]
fn a_work_offset_reaches_words_written_without_blanks() {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../reference/vectric-postp/database");
    let Ok(all) = std::fs::read_dir(dir) else { return }; // (not part of the published source)
    let (mut n, mut wrong) = (0, Vec::new());
    for e in all.flatten().filter(|e| e.path().extension().is_some_and(|x| x == "pp")) {
        let text: String = std::fs::read(e.path()).unwrap().iter().map(|&b| b as char).collect();
        let Ok(d) = post_from_vectric_pp(&text) else { continue };
        if !gcarve_core::postdef::writes_fixture(&d) {
            continue;
        }
        let mut j = job("01_Mill", vec![Toolpath { name: "T".into(), feed_xy: 100.0, feed_z: 30.0, moves: vec![gcarve_core::job::Move::rapid(Some(1.0), Some(1.0), Some(0.2)), gcarve_core::job::Move::linear(None, None, Some(-0.1)), gcarve_core::job::Move::linear(Some(3.0), None, None)], ..Default::default() }]);
        let plain = post_jobs(&[j.clone()], &d)[0].text.clone();
        j.fixture = 55;
        let t = post_jobs(&[j], &d)[0].text.clone();
        // outside comments, whatever stands before and after it
        let count = |t: &str, w: &str| t.lines().map(|l| l.split(['(', ';', '[']).next().unwrap_or("").to_uppercase()).map(|l| l.match_indices(w).filter(|(i, _)| !l[i + 3..].starts_with(|c: char| c.is_ascii_digit() || c == '.')).count()).sum::<usize>();
        n += usize::from(count(&plain, "G54") > 0);
        if count(&t, "G55") == 0 || count(&t, "G54") > 0 || t.lines().position(|l| l.trim() == "G55") < t.lines().position(|l| l.trim().starts_with('%')) && t.starts_with("G55") {
            wrong.push(e.file_name().to_string_lossy().into_owned());
        }
    }
    assert!(n > 100, "{n}");
    assert!(wrong.is_empty(), "{} styles: {:?}", wrong.len(), &wrong[..wrong.len().min(6)]);
}

/// Finished files instead of toolpaths: PROOF_DIR=<folder of .nc> (name "…_<diameter>.nc" not needed: PROOF_DIA, 0.25)
/// prints the deepest bite at the bit's middle and the worst straight plunge (share of the bit over standing wood).
#[test]
#[ignore]
fn measure_files() {
    let dir = std::env::var("PROOF_DIR").unwrap();
    let mut all: Vec<_> = std::fs::read_dir(dir).unwrap().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "nc")).collect();
    all.sort();
    for f in all {
        let text = std::fs::read_to_string(&f).unwrap();
        let dia: f64 = text.lines().find_map(|l| l.split("DIA ").nth(1)?.split_whitespace().next()?.parse().ok()).unwrap_or(0.25);
        let p = gcarve_core::gcode::parse_program(&text, 400.0);
        assert!(p.errors.is_empty() && !p.motions.is_empty(), "{f:?} {:?}", p.errors.first());
        let mut moves = Vec::new();
        for m in p.motions.iter().filter(|m| !m.machine_coords) {
            let pts = gcarve_core::gcode::motion_points(m, 0.001);
            for q in &pts[1..] {
                moves.push(gcarve_core::job::Move { kind: if m.kind == MoveType::Rapid { MoveType::Rapid } else { MoveType::Linear }, x: Some(q.x), y: Some(q.y), z: Some(q.z), ..Default::default() });
            }
        }
        let bite = worst_bite(&[Toolpath { moves: moves.clone(), ..Default::default() }], dia / 2.0);
        println!("{} {bite:.4} {:.2}", f.file_stem().unwrap().to_string_lossy(), worst_plunge(&moves, dia / 2.0));
    }
}

/// The largest share of the bit that stands on uncut wood when it goes straight down after a lift
fn worst_plunge(moves: &[gcarve_core::job::Move], r: f64) -> f64 {
    let (cell, nx) = (0.03, 600i32);
    let mut top = vec![0.0f64; (nx * 400) as usize];
    let k = (r / cell) as i32;
    let disc: Vec<(i32, i32)> = (-k..=k).flat_map(|i| (-k..=k).map(move |j| (i, j))).filter(|(i, j)| i * i + j * j <= k * k).collect();
    let (mut x, mut y, mut z, mut worst) = (0.0f64, 0.0f64, 1.0f64, 0.0f64);
    for mv in moves {
        let (tx, ty, tz) = (mv.x.unwrap(), mv.y.unwrap(), mv.z.unwrap());
        if mv.kind != MoveType::Rapid && tz < -1e-6 {
            let at = |t: f64| (((x + (tx - x) * t) / cell).round() as i32, ((y + (ty - y) * t) / cell).round() as i32);
            if (tx - x).hypot(ty - y) < 1e-6 && tz < z - 1e-3 {
                let (cx, cy) = at(1.0);
                let wood = disc.iter().filter(|(i, j)| top[((cy + j) * nx + cx + i) as usize] > tz + 0.01).count();
                worst = worst.max(wood as f64 / disc.len() as f64);
            }
            let n = ((tx - x).hypot(ty - y) / cell).ceil().max(1.0) as usize;
            for q in 0..=n {
                let (cx, cy) = at(q as f64 / n as f64);
                let pz = z + (tz - z) * q as f64 / n as f64;
                for (i, j) in &disc {
                    let c = &mut top[((cy + j) * nx + cx + i) as usize];
                    *c = c.min(pz);
                }
            }
        }
        (x, y, z) = (tx, ty, tz);
    }
    worst
}
