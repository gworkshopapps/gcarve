//! Golden cross-check against the C++ engine: rust/testdata/cam/*.json were written by rust/testdata/cam/gen/dump.cpp
//! (C++ core). Every generator runs on the same inputs here and must give the same moves (type and count equal,
//! coordinates within 1e-4 in), the same warnings, safety lines and WinCNC files.

use gcarve_core::cam::{self, generate, CamResult, Material, Op, Tool};
use gcarve_core::geom::{pt, Contour, Node};
use gcarve_core::relief::{generate_relief, load_stl, rasterize_relief, tip_height, Relief};
use gcarve_core::sim::{shade, simulate};
use gcarve_core::{post_wincnc, Move, MoveType, Toolpath};
use serde_json::Value;
use std::path::PathBuf;

const EPS: f64 = 1e-4;

fn data(name: &str) -> Value {
    // GCARVE_CAM_GOLDEN_DIR: compare against another dump (e.g. the FMA-on app library, see gen/build.sh)
    let dir = std::env::var("GCARVE_CAM_GOLDEN_DIR").map(PathBuf::from).unwrap_or_else(|_| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../testdata/cam"));
    let p = dir.join(name);
    serde_json::from_str(&std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()))).unwrap()
}
fn f(v: &Value) -> f64 {
    v.as_f64().unwrap()
}
fn of<T: serde::de::DeserializeOwned>(v: &Value) -> T {
    serde_json::from_value(v.clone()).unwrap()
}
fn contour(v: &Value) -> Contour {
    let nodes = v["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|n| {
            let a: Vec<f64> = n.as_array().unwrap().iter().map(f).collect();
            Node { p: pt(a[0], a[1]), inh: pt(a[2], a[3]), out: pt(a[4], a[5]), has_in: a[6] != 0.0, has_out: a[7] != 0.0 }
        })
        .collect();
    Contour { nodes, closed: v["closed"].as_bool().unwrap() }
}
fn contours(v: &Value) -> Vec<Contour> {
    v.as_array().unwrap().iter().map(contour).collect()
}
fn path(v: &Value) -> Toolpath {
    let kind = |k: u64| [MoveType::Rapid, MoveType::Linear, MoveType::ArcCw, MoveType::ArcCcw][k as usize];
    let moves = v["moves"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| {
            let a = m.as_array().unwrap();
            Move { kind: kind(a[0].as_u64().unwrap()), x: a[1].as_f64(), y: a[2].as_f64(), z: a[3].as_f64(), i: f(&a[4]), j: f(&a[5]) }
        })
        .collect();
    Toolpath { name: v["name"].as_str().unwrap().into(), tool: v["tool"].as_i64().unwrap() as i32, feed_xy: f(&v["feed_xy"]), feed_z: f(&v["feed_z"]), moves, comp: 0, plug: false, from_above: false, planned: false }
}
fn paths(v: &Value) -> Vec<Toolpath> {
    v.as_array().unwrap().iter().map(path).collect()
}
fn strs(v: &Value) -> Vec<String> {
    v.as_array().unwrap().iter().map(|s| s.as_str().unwrap().to_string()).collect()
}

/// Max coordinate difference over all moves, or why the paths don't match move-for-move.
fn compare(cpp: &[Toolpath], rust: &[Toolpath]) -> Result<f64, String> {
    if cpp.len() != rust.len() {
        return Err(format!("{} paths (C++) vs {} (Rust)", cpp.len(), rust.len()));
    }
    let mut worst: f64 = 0.0;
    for (k, (a, b)) in cpp.iter().zip(rust).enumerate() {
        if a.name != b.name || a.tool != b.tool || a.feed_xy != b.feed_xy || a.feed_z != b.feed_z {
            return Err(format!("path {k}: header {:?}/{}/{}/{} vs {:?}/{}/{}/{}", a.name, a.tool, a.feed_xy, a.feed_z, b.name, b.tool, b.feed_xy, b.feed_z));
        }
        if a.moves.len() != b.moves.len() {
            return Err(format!("path {k} ({}): {} moves (C++) vs {} (Rust)", a.name, a.moves.len(), b.moves.len()));
        }
        for (i, (p, q)) in a.moves.iter().zip(&b.moves).enumerate() {
            let d = |u: Option<f64>, v: Option<f64>| match (u, v) {
                (Some(u), Some(v)) => Ok((u - v).abs()),
                (None, None) => Ok(0.0),
                _ => Err(()),
            };
            let diff = [d(p.x, q.x), d(p.y, q.y), d(p.z, q.z), Ok((p.i - q.i).abs()), Ok((p.j - q.j).abs())];
            if p.kind != q.kind || diff.iter().any(|r| r.is_err()) {
                return Err(format!("path {k} move {i}: {p:?} vs {q:?}"));
            }
            let m = diff.iter().map(|r| *r.as_ref().unwrap()).fold(0.0, f64::max);
            if m > EPS {
                return Err(format!("path {k} move {i}: off by {m:e}: {p:?} vs {q:?}"));
            }
            worst = worst.max(m);
        }
    }
    Ok(worst)
}

fn check_result(cpp_paths: &Value, cpp_warn: &Value, r: &CamResult) -> Result<f64, String> {
    if strs(cpp_warn) != r.warnings {
        return Err(format!("warnings {:?} vs {:?}", strs(cpp_warn), r.warnings));
    }
    compare(&paths(cpp_paths), &r.paths)
}

#[test]
fn generators_match_cpp() {
    let cases = data("cases.json");
    let (mut report, mut failed) = (Vec::new(), Vec::new());
    for c in cases.as_array().unwrap() {
        let name = c["name"].as_str().unwrap();
        let op: Op = of(&c["op"]);
        let tool: Tool = of(&c["tool"]);
        let clear: Option<Tool> = if c["clear_tool"].is_null() { None } else { Some(of(&c["clear_tool"])) };
        let m: Material = of(&c["material"]);
        let cs = contours(&c["contours"]);
        let raw = match op.kind {
            cam::OpType::Pocket => cam::generate_pocket(&op, &tool, &cs, &m),
            cam::OpType::Drill => cam::generate_drill(&op, &tool, &cs, &m),
            cam::OpType::VCarve => cam::generate_vcarve(&op, &tool, &cs, &m, clear.as_ref()),
            cam::OpType::Bore => cam::generate_bore(&op, &tool, &cs, &m),
            cam::OpType::Inlay => cam::generate_inlay(&op, &tool, &cs, &m, clear.as_ref()),
            cam::OpType::Flute => cam::generate_flute(&op, &tool, &cs, &m),
            cam::OpType::Chamfer => cam::generate_chamfer(&op, &tool, &cs, &m),
            cam::OpType::Prism => cam::generate_prism(&op, &tool, &cs, &m),
            _ => cam::generate_profile(&op, &tool, &cs, &m),
        };
        let r = generate(&op, &tool, &cs, &m, clear.as_ref());
        // export pipeline on the same tools
        let tools: Vec<Tool> = of(&c["tools"]);
        let ops = [op.clone()];
        let gen = [r.paths.clone()];
        let taps: Vec<String> = cam::build_jobs(&ops, &tools, &gen, &m, "t").iter().map(post_wincnc).collect();
        // A profile cuts holes before the outline round them (inbox #241); C++ took the shorter tour, outline first.
        // The golden's two cuts are compared in the new order, and its G-code file (C++ order) is not compared.
        let holes_first = name == "profile_disc_with_hole";
        // inbox #264: C++'s short tour cut part of this pocket at full depth before its first pass (91 spots); passes
        // now keep their depth order, so the same moves come in another order and the G-code text differs
        let passes_in_order = name == "pocket_letters_eighth";
        // inbox #279: a ramped cut along an open line never reached full depth over its last ramp (C++ too); one
        // run back along the line at full depth now comes before the last lift. Compared without that run, and
        // the G-code text is not compared.
        let full_depth_run = name == "profile_open_on_ramp";
        // ticket #344: with a clearing end mill the V-bit no longer walks the skeleton through the floor the end mill
        // cleared (C++ did), so only the end-mill paths and the warnings are compared; cam_test checks the V-bit path
        let trimmed = matches!(name, "vcarve_clearance_tool" | "vcarve_start_depth" | "inlay_square");
        // ticket #344: skeleton spurs that carve under 0.002 in are dropped (C++ ran out to every vertex of a curve), so
        // the moves differ; the carved result is compared instead
        let pruned = matches!(name, "vcarve_ellipse" | "vcarve_letters" | "vcarve_letters_flat_layers");
        // 2026-12-19: the stages of a V-carve / inlay keep their order, end mills first (C++ ran them in a tour for the
        // shortest travel and numbered them by it): the same paths are compared whatever their order and number
        let by_stage = |mut v: Vec<Toolpath>| -> Vec<Toolpath> {
            v.iter_mut().for_each(|t| t.name.clear());
            v.sort_by(|a, b| {
                let first = |t: &Toolpath| t.moves.first().map_or((0.0, 0.0), |m| (m.x.unwrap_or(0.0), m.y.unwrap_or(0.0)));
                let deep = |t: &Toolpath| t.moves.iter().filter_map(|m| m.z).fold(0.0, f64::min);
                (a.moves.len(), deep(a), first(a)).partial_cmp(&(b.moves.len(), deep(b), first(b))).unwrap()
            });
            v
        };
        let same_carve = |cpp: &Value, warn: &Value, res: &CamResult| -> Result<f64, String> {
            if strs(warn) != res.warnings {
                return Err(format!("warnings {:?} vs {:?}", strs(warn), res.warnings));
            }
            let cpp = paths(cpp);
            if cpp.len() != res.paths.len() {
                return Err(format!("{} paths (C++) vs {} (Rust)", cpp.len(), res.paths.len()));
            }
            let mut worst: f64 = 0.0;
            for (a, b) in cpp.iter().zip(&res.paths) {
                let (ha, hb) = (simulate(&[(a, &tool)], &m, 1_000_000), simulate(&[(b, &tool)], &m, 1_000_000));
                for iy in 0..ha.ny {
                    for ix in 0..ha.nx {
                        let (x, y) = (ha.x0 + (ix as f64 + 0.5) * ha.res, ha.y0 + (iy as f64 + 0.5) * ha.res);
                        let (jx, jy) = (((x - hb.x0) / hb.res) as i32, ((y - hb.y0) / hb.res) as i32);
                        let db = if jx >= 0 && jy >= 0 && jx < hb.nx && jy < hb.ny { hb.depth[(jy * hb.nx + jx) as usize] } else { 0.0 };
                        worst = worst.max((ha.depth[(iy * ha.nx + ix) as usize] - db).abs() as f64);
                    }
                }
            }
            // 0.002 in at the surface plus a cell or two of grid on a 45° wall
            if worst > 0.002 + 2.0 * 0.004 { Err(format!("carves {worst:.4} in differently")) } else { Ok(worst) }
        };
        let end_mill_only = |cpp: &Value, warn: &Value, res: &CamResult| -> Result<f64, String> {
            if strs(warn) != res.warnings {
                return Err(format!("warnings {:?} vs {:?}", strs(warn), res.warnings));
            }
            let keep = |v: Vec<Toolpath>| -> Vec<Toolpath> { by_stage(v.into_iter().filter(|t| t.tool != -1).collect()) };
            compare(&keep(paths(cpp)), &keep(res.paths.clone()))
        };
        // 2026-12-17 / 12-20: sharp corners are cut to their full depth, and a V-bit clears a flat floor in fine passes
        // (C++ left ridges 40 % of the depth high). So the moves differ: nothing may be cut shallower than C++ did, and
        // nothing below the flat depth; cam_test checks the floor and the walls against the ideal shape.
        let cored = matches!(name, "bore_hole" | "bore_two_odd_pitch");
        // pocket_ramp: the stretch under the ramp is cut flat as well now (C++ left a wedge, review 2026-12-30)
        let finer = matches!(name, "pocket_ramp" | "vcarve_flat_depth" | "vcarve_too_wide" | "vcarve_clearance_too_big" | "vcarve_start_depth_no_endmill" | "vcarve_letters_flat_clear" | "inlay_star_no_clear");
        let no_shallower = |cpp: &Value, warn: &Value, res: &CamResult| -> Result<f64, String> {
            if strs(warn) != res.warnings {
                return Err(format!("warnings {:?} vs {:?}", strs(warn), res.warnings));
            }
            // stage by stage, whatever their order: an inlay's two halves lie at different places
            let all = |v: &[Toolpath]| simulate(&v.iter().map(|p| (p, &tool)).collect::<Vec<_>>(), &m, 150_000);
            let cpp: Vec<Toolpath> = paths(cpp).into_iter().filter(|t| t.tool == -1).collect();
            let own: Vec<Toolpath> = res.paths.iter().filter(|t| t.tool == -1).cloned().collect();
            if cpp.len() != own.len() {
                return Err(format!("{} paths (C++) vs {} (Rust)", cpp.len(), own.len()));
            }
            let (ha, hb) = (all(&cpp), all(&own));
            let mut worst: f64 = 0.0;
            for iy in 0..ha.ny {
                for ix in 0..ha.nx {
                    let (x, y) = (ha.x0 + (ix as f64 + 0.5) * ha.res, ha.y0 + (iy as f64 + 0.5) * ha.res);
                    let (jx, jy) = (((x - hb.x0) / hb.res) as i32, ((y - hb.y0) / hb.res) as i32);
                    let db = if jx >= 0 && jy >= 0 && jx < hb.nx && jy < hb.ny { hb.depth[(jy * hb.nx + jx) as usize] } else { 0.0 };
                    worst = worst.max((ha.depth[(iy * ha.nx + ix) as usize] - db) as f64);
                }
            }
            let low = |v: &[Toolpath]| v.iter().flat_map(|t| &t.moves).filter_map(|q| q.z).fold(0.0, f64::min);
            if low(&own) < low(&cpp) - 1e-6 {
                return Err(format!("goes to {} (C++ {})", low(&own), low(&cpp)));
            }
            // the skeleton's thinned spurs and a cell or two of grid on the walls
            if worst > 0.002 + 2.0 * ha.res { Err(format!("cuts {worst:.4} in shallower")) } else { Ok(worst) }
        };
        let (raw, r_cmp) = if full_depth_run {
            let cpp_len: Vec<usize> = paths(&c["paths"]).iter().map(|p| p.moves.len()).collect();
            let cut = |mut res: cam::CamResult| {
                for (p, n) in res.paths.iter_mut().zip(&cpp_len) {
                    let extra = p.moves.len() - n;
                    let at = p.moves.len() - 1 - extra;
                    let run: Vec<_> = p.moves.drain(at..at + extra).collect();
                    assert!(extra > 0 && run.iter().all(|q| q.z.is_some_and(|z| (z + op.depth).abs() < 1e-9)), "the added run is at full depth");
                    let (x, y) = (p.moves[at - 1].x, p.moves[at - 1].y); // the lift is now at the other end of the line
                    let lift = p.moves.last_mut().unwrap();
                    assert!(lift.kind == MoveType::Rapid && lift.x == run.last().unwrap().x && lift.y == run.last().unwrap().y);
                    (lift.x, lift.y) = (x, y);
                }
                res
            };
            (cut(raw), cut(r.clone()))
        } else if cored {
            // 2026-12-23: a hole wider than two bits is cleared from the middle first (C++ left a post in it); the last
            // lap down the wall is the C++ one
            let cpp_len: Vec<usize> = paths(&c["paths"]).iter().map(|p| p.moves.len()).collect();
            let last = |mut res: cam::CamResult| {
                for (p, n) in res.paths.iter_mut().zip(&cpp_len) {
                    p.moves.drain(..p.moves.len() - n);
                }
                res
            };
            (last(raw), last(r.clone()))
        } else {
            (raw, r.clone())
        };
        let checks = (|| {
            let r = &r_cmp;
            let d_raw = if finer { no_shallower(&c["raw"], &c["raw_warnings"], &raw) } else if trimmed { end_mill_only(&c["raw"], &c["raw_warnings"], &raw) } else if pruned { same_carve(&c["raw"], &c["raw_warnings"], &raw) } else { check_result(&c["raw"], &c["raw_warnings"], &raw) }.map_err(|e| format!("raw: {e}"))?;
            let d = if trimmed {
                end_mill_only(&c["paths"], &c["warnings"], r).map_err(|e| format!("generate: {e}"))?
            } else if pruned {
                same_carve(&c["paths"], &c["warnings"], r).map_err(|e| format!("generate: {e}"))?
            } else if passes_in_order {
                let key = |t: &Toolpath| {
                    let mut v: Vec<String> = t.moves.iter().map(|m| format!("{:?} {:.4?} {:.4?} {:.4?}", m.kind, m.x, m.y, m.z)).collect();
                    v.sort();
                    v
                };
                let cpp = paths(&c["paths"]);
                if cpp.len() != r.paths.len() || cpp.iter().zip(&r.paths).any(|(a, b)| key(a) != key(b)) {
                    return Err("generate: not the same moves in another order".to_string());
                }
                0.0
            } else if finer {
                no_shallower(&c["paths"], &c["warnings"], r).map_err(|e| format!("generate: {e}"))?
            } else if holes_first {
                let mut cpp = paths(&c["paths"]);
                let (a, b) = cpp.split_at_mut(1);
                std::mem::swap(&mut a[0].moves, &mut b[0].moves);
                compare(&cpp, &r.paths).map_err(|e| format!("generate: {e}"))?
            } else {
                check_result(&c["paths"], &c["warnings"], r).map_err(|e| format!("generate: {e}"))?
            };
            if strs(&c["safety"]) != cam::safety_issues(&ops, &tools, &gen, &m) {
                return Err("safety lines differ".to_string());
            }
            if !holes_first && !passes_in_order && !full_depth_run && !cored && !finer && !trimmed && !pruned && strs(&c["taps"]) != taps {
                return Err("WinCNC output differs".to_string());
            }
            Ok((d_raw, d))
        })();
        let moves: usize = r.paths.iter().map(|p| p.moves.len()).sum();
        match checks {
            Ok((d_raw, d)) => report.push(format!("{name:40} {moves:6} moves  max diff raw {d_raw:.1e} generate {d:.1e}")),
            Err(e) => failed.push(format!("{name}: {e}")),
        }
    }
    println!("{}", report.join("\n"));
    assert!(failed.is_empty(), "{} of {} cases differ from C++:\n{}", failed.len(), cases.as_array().unwrap().len(), failed.join("\n"));
}

#[test]
fn compare_sample_pipeline_matches_cpp() {
    let c = data("compare.json");
    let m: Material = of(&c["material"]);
    let tools: Vec<Tool> = of(&c["tools"]);
    let ops: Vec<Op> = of(&c["ops"]);
    let mut gen = Vec::new();
    for (k, op) in ops.iter().enumerate() {
        let cs = contours(&c["layers"][k]);
        let r = generate(op, &tools[op.tool as usize], &cs, &m, None);
        let d = compare(&paths(&c["generated"][k]), &r.paths).unwrap_or_else(|e| panic!("compare {}: {e}", op.name));
        println!("compare {:8} max diff {d:.1e}", op.name);
        gen.push(r.paths);
    }
    let jobs = cam::build_jobs(&ops, &tools, &gen, &m, "09:09 PM, Tuesday December 17 2024");
    let taps: Vec<String> = jobs.iter().map(post_wincnc).collect();
    let want = strs(&c["taps"]);
    assert_eq!(want.len(), taps.len());
    for (a, b) in want.iter().zip(&taps) {
        assert!(a == b, "WinCNC output differs from C++ (first diff at line {:?})", a.lines().zip(b.lines()).position(|(x, y)| x != y));
    }
    let mut air = jobs.clone();
    cam::make_air_cut(&mut air, cam::air_cut_raise(&m));
    assert_eq!(strs(&c["aircut_taps"]), air.iter().map(post_wincnc).collect::<Vec<_>>());
    let tbl = Material { z_bottom: true, origin: 4, ..m.clone() };
    assert_eq!(strs(&c["table_centre_taps"]), cam::build_jobs(&ops, &tools, &gen, &tbl, "t").iter().map(post_wincnc).collect::<Vec<_>>());
    assert_eq!(strs(&c["safety"]), cam::safety_issues(&ops, &tools, &gen, &m));
}

/// 3D rows: C++ lifted at the end of every row, we stay down (inbox #471). So: the same toolpaths, and every point C++
/// cuts at is one of ours.
fn compare_cuts(cpp: &[Toolpath], rust: &[Toolpath]) -> Result<f64, String> {
    if cpp.len() != rust.len() {
        return Err(format!("{} paths (C++) vs {} (Rust)", cpp.len(), rust.len()));
    }
    let mut worst: f64 = 0.0;
    for (a, b) in cpp.iter().zip(rust) {
        if a.name != b.name || a.tool != b.tool || a.feed_xy != b.feed_xy || a.feed_z != b.feed_z {
            return Err(format!("{:?} vs {:?}", a.name, b.name));
        }
        let cuts = |tp: &Toolpath| -> Vec<[f64; 3]> { tp.moves.iter().filter(|m| m.kind == MoveType::Linear).map(|m| [m.x.unwrap(), m.y.unwrap(), m.z.unwrap()]).collect() };
        let ours = cuts(b);
        for p in cuts(a) {
            let d = ours.iter().map(|q| (0..3).map(|i| (p[i] - q[i]).abs()).fold(0.0, f64::max)).fold(f64::MAX, f64::min);
            // a row cut the other way round is thinned from its other end, by at most the thinning's 0.0005 in
            if d > EPS && !ours.windows(2).any(|w| on_line(p, w[0], w[1])) {
                return Err(format!("{}: C++ cuts at {p:?}, {d} from ours", a.name));
            }
            worst = worst.max(if d > EPS { 0.0 } else { d });
        }
    }
    Ok(worst)
}

/// `p` within 0.001 in of the line from `a` to `b`
fn on_line(p: [f64; 3], a: [f64; 3], b: [f64; 3]) -> bool {
    let dot = |u: [f64; 3], v: [f64; 3]| u[0] * v[0] + u[1] * v[1] + u[2] * v[2];
    let sub = |u: [f64; 3], v: [f64; 3]| [u[0] - v[0], u[1] - v[1], u[2] - v[2]];
    let ab = sub(b, a);
    let t = (dot(sub(p, a), ab) / dot(ab, ab).max(1e-18)).clamp(0.0, 1.0);
    let e = sub(p, [a[0] + ab[0] * t, a[1] + ab[1] * t, a[2] + ab[2] * t]);
    dot(e, e).sqrt() < 0.001
}

#[test]
fn relief_and_sim_match_cpp() {
    let c = data("relief_sim.json");
    let stl = std::fs::read(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../samples/pyramid.stl")).unwrap();
    let tris = load_stl(&stl).unwrap();
    assert_eq!(tris.len() as u64, c["triangles"].as_u64().unwrap());
    let mut r = Relief { x: 1.0, y: 1.0, w: 2.0, h: 2.0, depth: 0.3, ..Default::default() };
    rasterize_relief(&tris, &mut r, 40000);
    assert_eq!((r.nx as i64, r.ny as i64), (c["nx"].as_i64().unwrap(), c["ny"].as_i64().unwrap()));
    let h: Vec<f32> = c["height"].as_array().unwrap().iter().map(|v| f(v) as f32).collect();
    assert_eq!(h, r.height, "rasterized heights");
    let mut rm = Relief { mirror: true, w: 3.0, ..r.clone() };
    rasterize_relief(&tris, &mut rm, 5000);
    let hm: Vec<f32> = c["mirror_height"].as_array().unwrap().iter().map(|v| f(v) as f32).collect();
    assert_eq!(hm, rm.height, "mirrored heights");

    let (ball, flat, vee): (Tool, Tool, Tool) = (of(&c["ball"]), of(&c["flat"]), of(&c["vee"]));
    let mut tips = Vec::new();
    let mut x = 0.8;
    while x <= 3.2 {
        let mut y = 0.9;
        while y <= 3.1 {
            for t in [&ball, &flat, &vee] {
                tips.push(tip_height(&r, t, x, y, 0.01));
            }
            y += 0.35;
        }
        x += 0.3;
    }
    let want: Vec<f64> = c["tips"].as_array().unwrap().iter().map(f).collect();
    assert_eq!(want.len(), tips.len());
    let dt = want.iter().zip(&tips).map(|(a, b)| (a - b).abs()).fold(0.0, f64::max);
    assert!(dt < 1e-12, "tip heights off by {dt:e}"); // last-ulp differences in libm hypot/sqrt only

    let (op, op_y): (Op, Op) = (of(&c["op"]), of(&c["op_y"]));
    let m: Material = of(&c["material"]);
    let bnd = contours(&c["boundary"]);
    let a = generate_relief(&op, &ball, Some(&flat), &r, &m, None);
    assert_eq!(strs(&c["warnings"]), a.warnings);
    let d1 = compare_cuts(&paths(&c["rough_finish"]), &a.paths).unwrap_or_else(|e| panic!("relief rough+finish: {e}"));
    let b = generate_relief(&op, &ball, None, &r, &m, Some(&bnd));
    let d2 = compare_cuts(&paths(&c["bounded"]), &b.paths).unwrap_or_else(|e| panic!("relief bounded: {e}"));
    let cc = generate_relief(&op_y, &vee, None, &rm, &m, None);
    let d3 = compare_cuts(&paths(&c["vee_y_mirror"]), &cc.paths).unwrap_or_else(|e| panic!("relief vee/y/mirror: {e}"));
    println!("relief max diff {d1:.1e} {d2:.1e} {d3:.1e}");

    let sm: Material = of(&c["sim_material"]);
    let sp = paths(&c["sim_paths"]);
    let st: Vec<Tool> = of(&c["sim_tools"]);
    let pairs: Vec<(&Toolpath, &Tool)> = sp.iter().zip(&st).collect();
    let hf = simulate(&pairs, &sm, 20000);
    let s = &c["sim"];
    assert_eq!((hf.nx as i64, hf.ny as i64), (s["nx"].as_i64().unwrap(), s["ny"].as_i64().unwrap()));
    assert_eq!((hf.res, hf.x0, hf.y0), (f(&s["res"]), f(&s["x0"]), f(&s["y0"])));
    let depth: Vec<f32> = s["depth"].as_array().unwrap().iter().map(|v| f(v) as f32).collect();
    assert_eq!(depth, hf.depth, "sim depths");
    let img: Vec<u8> = s["img"].as_array().unwrap().iter().map(|v| v.as_u64().unwrap() as u8).collect();
    assert_eq!(img, shade(&hf, &sm), "shaded image");
}
