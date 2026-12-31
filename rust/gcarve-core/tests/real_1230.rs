//! REAL_LIST=<file with a path of a .crv or .tlp per line> REAL_PART=0/4: how many pockets of real projects take more than
//! one pass at once, sorted for a shorter way against the planned order (blind review 2026-12-30).
use gcarve_core::document::{Document, OpType};
use gcarve_core::job::{MoveType, Toolpath};

/// the deepest bite at the bit's middle, over a grid as large as the cut
fn bite(paths: &[Toolpath], r: f64) -> f64 {
    let cell = (r / 4.0).clamp(0.015, 0.05);
    let pts = || paths.iter().flat_map(|t| &t.moves);
    let lim = |f: fn(&gcarve_core::job::Move) -> Option<f64>| pts().filter_map(f).fold((f64::MAX, f64::MIN), |a, v| (a.0.min(v), a.1.max(v)));
    let ((x0, x1), (y0, y1)) = (lim(|m| m.x), lim(|m| m.y));
    if x1 < x0 || y1 < y0 {
        return 0.0;
    }
    let k = ((r - cell) / cell).max(0.0) as i64;
    let (nx, ny) = (((x1 - x0) / cell) as i64 + 2 * k + 4, ((y1 - y0) / cell) as i64 + 2 * k + 4);
    if nx * ny > 60_000_000 {
        return -1.0;
    }
    let mut top = vec![0.0f32; (nx * ny) as usize];
    let disc: Vec<(i64, i64)> = (-k..=k).flat_map(|i| (-k..=k).map(move |j| (i, j))).filter(|(i, j)| i * i + j * j <= k * k).collect();
    let (mut x, mut y, mut z, mut worst) = (x0, y0, 1.0f64, 0.0f64);
    for mv in pts() {
        let (tx, ty, tz) = (mv.x.unwrap_or(x), mv.y.unwrap_or(y), mv.z.unwrap_or(z));
        if mv.kind != MoveType::Rapid && tz < -1e-6 {
            let n = ((tx - x).hypot(ty - y) / cell).ceil().max(1.0) as usize;
            for q in 0..=n {
                let t = q as f64 / n as f64;
                let (cx, cy, pz) = (((x + (tx - x) * t - x0) / cell).round() as i64 + k + 1, ((y + (ty - y) * t - y0) / cell).round() as i64 + k + 1, z + (tz - z) * t);
                worst = worst.max(f64::from(top[(cy * nx + cx) as usize]) - pz);
                for (i, j) in &disc {
                    let c = &mut top[((cy + j) * nx + cx + i) as usize];
                    *c = c.min(pz as f32);
                }
            }
        }
        (x, y, z) = (tx, ty, tz);
    }
    worst
}

#[test]
#[ignore]
fn real_projects() {
    let list = std::fs::read_to_string(std::env::var("REAL_LIST").unwrap()).unwrap();
    let part = std::env::var("REAL_PART").unwrap_or("0/1".into());
    let (k, n) = part.split_once('/').map(|(a, b)| (a.parse::<usize>().unwrap(), b.parse::<usize>().unwrap())).unwrap();
    for f in list.lines().enumerate().filter(|(i, _)| i % n == k).map(|x| x.1) {
        let Ok(b) = std::fs::read(f) else { println!("FILE unreadable"); continue };
        let doc: Result<Document, String> = if f.to_lowercase().ends_with(".crv") { gcarve_core::crv::import_crv(&b).map(|r| r.0) } else { gcarve_core::project::load_project(&String::from_utf8_lossy(&b)) };
        let Ok(mut d) = doc else { println!("FILE unreadable"); continue };
        let (mut pockets, mut bad, mut deepest, mut moved) = (0, 0, 0.0f64, 0);
        for sheet in 0..d.sheets.len().max(1) {
            if d.sheets.len() > 1 {
                d.set_active_sheet(sheet as i32);
            }
            for i in 0..d.ops.len() {
                let op = d.ops[i].clone();
                let step = usize::try_from(op.tool).ok().and_then(|t| d.tools.get(t)).map_or(0.0, |t| if op.stepdown > 0.0 { op.stepdown } else { t.stepdown });
                // (a V-carve's flat floor is cleared like a pocket, with the clearing bit's own passes)
                let floor = matches!(op.kind, OpType::VCarve | OpType::Inlay) && op.clear_tools().next().is_some();
                if op.kind != OpType::Pocket && !floor || step <= 0.0 || !floor && op.depth <= step + 1e-6 || d.op_shape_ids_on(&op, sheet as i32).is_empty() {
                    continue;
                }
                let run = |keep: bool| {
                    let mut one = d.clone();
                    one.ops = vec![op.clone()];
                    one.ops[0].keep_order = keep;
                    let g = gcarve_core::pipeline::regenerate(&one);
                    (g.paths[0].iter().filter(|tp| !floor || tp.tool >= 0 && tp.tool != op.tool).map(|tp| { let t = if tp.tool >= 0 { tp.tool } else { op.tool }; bite(std::slice::from_ref(tp), d.tools[t as usize].diameter / 2.0) }).fold(0.0, f64::max), format!("{:?}", g.paths[0].iter().map(|t| t.moves.iter().map(|m| m.x.unwrap_or(0.0)).enumerate().map(|(i, x)| x * (i % 97) as f64).sum::<f64>()).collect::<Vec<_>>()))
                };
                let ((planned, a), (sorted, b)) = (run(true), run(false));
                moved += u32::from(a != b);
                pockets += 1;
                if sorted > planned + 0.01 {
                    bad += 1;
                    deepest = deepest.max(sorted / step);
                }
            }
        }
        println!("FILE pockets {pockets} bad {bad} worst {deepest:.2} sorted {moved}");
    }
}
