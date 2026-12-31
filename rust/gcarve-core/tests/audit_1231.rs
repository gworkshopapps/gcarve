//! What the audit of 2026-12-31 (every finding of ten days of reviews, run as a test) found open in 0.1.95 and 0.1.96 repairs.

use gcarve_core::cam::{self, generate};
use gcarve_core::catalog::Catalog;
use gcarve_core::document::{Document, MachineLimits, Material, Op, OpType, Relief, Side, Tool};
use gcarve_core::feeds::{classify_material, MaterialClass};
use gcarve_core::geom::{make_ellipse, make_polyline, make_rect, pt, Contour};
use gcarve_core::job::{Job, Move, MoveType, Toolpath};
use gcarve_core::pipeline;
use gcarve_core::postdef::{post_jobs, post_library};
use gcarve_core::project::{load_clip, save_clip};

fn mill(diameter: f64) -> Tool {
    Tool { name: "Mill".into(), diameter, stepdown: 0.25, feed_xy: 100.0, feed_z: 30.0, rpm: 16000, ..Default::default() }
}
/// a drawing with one toolpath over `shapes`
fn doc(w: f64, h: f64, tool: Tool, shapes: Vec<Contour>, op: Op) -> Document {
    let mut d = Document::default();
    d.material = Material { w, h, t: 0.75, auto_feeds: false, ..Default::default() };
    d.tools = vec![tool];
    d.sync_sheet();
    let ids = shapes.into_iter().map(|c| d.add(c, None)).collect();
    d.ops = vec![Op { name: "Op".into(), shape_ids: ids, tabs: false, ..op }];
    d
}
/// a job that starts at x, 2 and cuts 2 in along X
fn job(tool: &str, x: f64) -> Job {
    let moves = vec![Move::rapid(Some(x), Some(2.0), None), Move::rapid(None, None, Some(0.8)), Move::linear(None, None, Some(-0.4)), Move::linear(Some(x + 2.0), Some(2.0), None), Move::rapid(None, None, Some(0.8))];
    let tp = Toolpath { name: "Cut".into(), feed_xy: 100.0, feed_z: 50.0, moves, ..Default::default() };
    Job { filename: "part".into(), tool: tool.into(), rpm: 12000, toolpaths: vec![tp], safe_z: 0.8, board: [24.0, 12.0, 0.75], ..Default::default() }
}

/// blind2-cut 1 (fourth row): the spindle can't go slow enough, and the speed goes over what the bit's MAKER allows. Only
/// repaired for bits of 1 in and more.
#[test]
fn a_bit_is_never_pushed_past_its_makers_speed_by_a_spindle_that_cannot_go_slower() {
    let c = Catalog::from_published(include_str!("../../../site/public/data/catalog.json")).unwrap();
    let mut d = doc(24.0, 24.0, mill(0.25), vec![], Op::default());
    d.material.kind = "Plywood".into();
    d.material.auto_feeds = true;
    d.material.machine = Some(MachineLimits { name: "Trim router".into(), rpm_min: 16000.0, rpm_max: 27000.0, feed_xy: 200.0, ..Default::default() });
    d.sync_sheet();
    let (mut seen, mut wrong) = (0, Vec::new());
    for b in &c.bits {
        let Some(max) = b.max_rpm.filter(|m| *m < 16000.0) else { continue };
        seen += 1;
        d.tools = vec![c.bit_tool(b)];
        let t = pipeline::tool_for_cut(&d, 0);
        if f64::from(t.rpm) > max + 1.0 && !pipeline::machine_issues(&d, std::slice::from_ref(&t)).iter().any(|s| s.contains("RPM")) {
            wrong.push(format!("{}: {} of {max}", b.id, t.rpm));
        }
    }
    assert!(seen > 50, "{seen}");
    assert!(wrong.is_empty(), "{} of {seen} bits, nothing said: {:?}", wrong.len(), &wrong[..wrong.len().min(6)]);
}

/// blind2-cut small 4: a bit without a cutting length: 0.75 x the diameter in one pass, 2.25 in for a 3 in surfacing cutter,
/// whose knives are a fraction of an inch long.
#[test]
fn a_big_cutter_without_a_cutting_length_is_not_told_to_go_inches_deep() {
    let mut d = doc(24.0, 24.0, mill(1.0), vec![], Op::default());
    for kind in ["Plywood", "MDF", "Pine", "Oak"] {
        d.material.kind = kind.into();
        for dia in [2.5, 3.0, 4.0] {
            let s = pipeline::suggest(&d, &Tool { diameter: dia, cut_length: 0.0, ..mill(dia) });
            assert!(s.stepdown <= 1.0, "{kind}, {dia} in cutter: {} in per pass", s.stepdown);
        }
    }
}

/// blind2-cut small 2
#[test]
fn steel_g10_and_carbon_fiber_are_no_hardwood() {
    for m in ["Steel", "G10", "Carbon fiber"] {
        assert_ne!(classify_material(m), MaterialClass::Hardwood, "{m}");
        assert!(gcarve_core::feeds::unknown_material(m).is_some(), "{m}");
    }
    for m in ["Carbon fiber laminate", "G10 laminate", "2-ply carbon fiber", "Phenolic laminate", "Stainless steel"] {
        assert!(gcarve_core::feeds::unknown_material(m).is_some() && classify_material(m) == MaterialClass::Aluminum, "{m}");
    }
    for m in ["Phenolic plywood", "Laminate", "Plywood", "Oak", "Ironwood", "MDF"] {
        assert!(gcarve_core::feeds::unknown_material(m).is_none(), "{m}");
    }
}

/// blind2-cut small 1: the thread mill goes to the bottom in the middle of the hole.
#[test]
fn thread_milling_says_that_the_hole_must_be_there() {
    let d = doc(12.0, 12.0, mill(0.25), vec![make_ellipse(3.0, 3.0, 0.25, 0.25)], Op { kind: OpType::Bore, depth: 0.5, thread_pitch: 0.05, ..Default::default() });
    let g = pipeline::regenerate(&d);
    assert!(!g.paths[0].is_empty());
    assert!(!g.warnings.is_empty() || !pipeline::order_issues(&d).is_empty(), "nothing said");
}

/// blind2-cut small 3: a valley with upright walls the clearing mill can't enter: the finishing bit meets 0.5 in at once.
#[test]
fn a_moulding_valley_the_clearing_bit_cannot_enter_is_cut_in_passes_or_said() {
    let mut d = doc(12.0, 10.0, mill(0.125), vec![make_polyline(&[pt(1.0, 5.0), pt(9.0, 5.0)], false)], Op { kind: OpType::Flute, depth: 0.5, stepdown: 0.1, clear_tool: 1, ..Default::default() });
    d.tools.push(Tool { name: "Big".into(), ..mill(0.5) });
    d.ops[0].section = d.add(make_polyline(&[pt(0.0, 9.0), pt(0.5, 9.0), pt(0.5, 8.5), pt(0.8, 8.5), pt(0.8, 9.0), pt(1.3, 9.0)], false), None);
    let g = pipeline::regenerate(&d);
    let z: Vec<f64> = g.paths[0].iter().filter(|t| t.tool < 0).flat_map(|t| &t.moves).filter(|m| m.kind != MoveType::Rapid).filter_map(|m| m.z).collect();
    assert!(z.iter().any(|z| *z < -0.45), "the valley is cut: {z:?} {:?}", g.warnings);
    assert!(!g.warnings.is_empty() || z.iter().any(|z| (-0.4..-0.05).contains(z)), "0.5 in of solid wood at once with a 1/8 in bit, nothing said");
}

/// blind1-cut2 small 2 (`cut_cells`): rings of a wide bit lie further apart than the cells reach, so a deeper groove midway
/// between two of them isn't "along the same line" and goes before the pocket.
#[test]
fn a_groove_between_the_rings_of_a_wide_bit_waits_for_the_pocket() {
    let m = Material { w: 12.0, h: 12.0, t: 0.75, ..Default::default() };
    let t = Tool { stepdown: 0.5, ..mill(1.0) };
    let pocket = generate(&Op { kind: OpType::Pocket, name: "Pocket".into(), depth: 0.25, stepover: 0.4, ..Default::default() }, &t, &[make_rect(1.0, 1.0, 9.0, 9.0)], &m, None).paths;
    let groove = generate(&Op { kind: OpType::Profile, name: "Groove".into(), side: Side::On, depth: 0.5, tabs: false, ..Default::default() }, &t, &[make_polyline(&[pt(4.0, 1.7), pt(6.0, 1.7)], false)], &m, None).paths;
    let mut j = [Job { toolpaths: [pocket, groove].concat(), board: [12.0, 12.0, 0.75], kerf: 1.0, ..job("Mill", 0.0) }];
    cam::merge_jobs(&mut j);
    let names: Vec<&str> = j[0].toolpaths.iter().map(|t| t.name.as_str()).collect();
    assert_eq!(names, ["Pocket", "Groove"], "the groove is cut 0.5 in deep in solid wood");
}

/// machine D2: repaired for the Two Trees ED1; asked of every style: after a file's start and after each M6, no move
/// sideways before one that names Z.
#[test]
fn no_built_in_style_goes_sideways_before_it_lifts() {
    let mut bad = Vec::new();
    for d in post_library().iter().filter(|d| d.plasma.is_empty() && d.linear.contains('G') && d.rapid.contains(['Z', 'z'])) {
        for f in post_jobs(&[job("End Mill", 2.0), job("V-Bit", 5.0)], d) {
            let mut lifted = false;
            for l in f.text.lines().filter(|l| !l.trim_start().starts_with(['\'', '%', '/', ':', '<', '$', '&'])) {
                let w = gcarve_core::heightmap::words(l);
                let has = |c: char| w.iter().any(|(k, v)| *k == c && v.starts_with(|n: char| n.is_ascii_digit() || matches!(n, '-' | '+' | '.')));
                let code = |c: char, n: &[f64]| w.iter().any(|(k, v)| *k == c && v.parse::<f64>().is_ok_and(|v| n.contains(&v)));
                if code('M', &[6.0]) {
                    lifted = false;
                }
                if code('G', &[4.0, 10.0, 52.0, 92.0]) {
                    continue; // no move
                }
                if (has('X') || has('Y')) && !lifted && !has('Z') {
                    bad.push(format!("{}: {l}", d.id));
                    break;
                }
                lifted |= has('Z');
            }
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");
}

/// CODE-REVIEW-2026-12-23, open: the numbers of the 3D model and of the moulding's cross-section mean something else there.
#[test]
fn a_toolpath_pasted_into_another_drawing_forgets_the_old_ones_model_and_section() {
    let mut a = doc(12.0, 12.0, mill(0.25), vec![make_rect(1.0, 1.0, 3.0, 3.0)], Op { kind: OpType::Pocket, depth: 0.1, project_on: 1, ..Default::default() });
    a.reliefs = vec![Relief { id: 1, w: 4.0, h: 4.0, depth: 0.2, nx: 2, ny: 2, height: vec![1.0; 4], ..Default::default() }];
    let rail = a.add(make_polyline(&[pt(1.0, 5.0), pt(9.0, 5.0)], false), None);
    let section = a.add(make_polyline(&[pt(0.0, 9.0), pt(1.0, 8.8)], false), None);
    a.ops.push(Op { kind: OpType::Flute, name: "Moulding".into(), section, shape_ids: vec![rail], ..Default::default() });
    let copied = [a.ops[0].shape_ids[0], rail].into_iter().collect();
    // the other drawing has a model 1 and enough shapes of its own
    let mut b = doc(12.0, 12.0, mill(0.25), (0..6).map(|k| make_rect(f64::from(k), 6.0, f64::from(k) + 0.5, 7.0)).collect(), Op::default());
    b.ops.clear();
    b.reliefs = vec![Relief { id: 1, name: "another model".into(), w: 8.0, h: 8.0, depth: 0.7, nx: 2, ny: 2, height: vec![0.0; 4], ..Default::default() }];
    let own: Vec<i32> = b.shapes.iter().map(|s| s.id).collect();
    load_clip(&save_clip(&a, &copied), &mut b, pt(0.0, 0.0));
    assert_eq!(b.ops.len(), 2);
    assert_eq!(b.ops[0].project_on, 0, "it follows a model it was not made for, 0.7 in deep");
    assert!(!own.contains(&b.ops[1].section), "its cross-section is a square of the other drawing");
    let g = pipeline::regenerate(&b);
    assert!(g.paths[1].is_empty() && b.ops[1].name.contains("cross-section is not here"), "a moulding without its cross-section is no plain flute");
    // in its own drawing it keeps both, also as a copy
    let n = a.ops.len();
    load_clip(&save_clip(&a, &copied), &mut a, pt(0.5, 0.5));
    assert!(a.ops.len() == n + 2 && a.ops[n].project_on == 1 && a.ops[n + 1].section == section && !a.ops[n].name.contains("not here"));
    // the first shape made into a model is "Shape 1" in every drawing
    a.reliefs[0].name = "Shape 1".into();
    b.reliefs[0].name = "Shape 1".into();
    a.ops[0] = Op { kind: OpType::Relief, relief: 0, ..a.ops[0].clone() };
    let k = b.ops.len();
    load_clip(&save_clip(&a, &copied), &mut b, pt(0.0, 0.0));
    assert!(b.ops[k].relief == -1, "all models of the other drawing");
}

/// new, found by this audit: VCarve calls its V-bits "V-Bit (90.0° - 1 1/4")", the reader takes plain ASCII names only, and the
/// toolpath is gone without a word (compare.crv holds a Profile, a Pocket, a Drill and a V-carve).
#[test]
fn a_toolpath_with_a_degree_sign_in_its_bits_name_comes_in() {
    let Ok(b) = std::fs::read("../../samples/compare/vcarve/compare.crv") else { return }; // not in the public copy
    let (d, note) = gcarve_core::crv::import_crv(&b).unwrap();
    for k in [OpType::Profile, OpType::Pocket, OpType::Drill, OpType::VCarve] {
        assert!(d.ops.iter().any(|o| o.kind == k), "no {k:?}: {note}");
    }
}

/// Wide cutters whose maker gives no limit (and those typed in): never faster than their size allows, on any spindle.
#[test]
fn wide_cutters_turn_no_faster_than_their_size_allows() {
    for (dia, most) in [(1.0, 16000), (2.49, 16000), (2.5, 12000), (3.5, 12000), (3.51, 10000), (4.0, 10000)] {
        let mut d = doc(24.0, 24.0, mill(dia), vec![make_rect(2.0, 2.0, 20.0, 20.0)], Op { kind: OpType::Pocket, depth: 0.05, ..Default::default() });
        (d.material.kind, d.material.auto_feeds) = ("Plywood".into(), true);
        for min in [0.0, 16000.0] {
            d.material.machine = Some(MachineLimits { name: "M".into(), rpm_min: min, rpm_max: 24000.0, feed_xy: 200.0, ..Default::default() });
            d.sync_sheet();
            let t = pipeline::tool_for_cut(&d, 0);
            assert_eq!(t.rpm, most, "{dia} in, spindle from {min}");
            let said = pipeline::regenerate(&d).warnings.iter().any(|w| w.contains("Don't use this bit on this machine"));
            assert_eq!(said, min > f64::from(most), "{dia} in, spindle from {min}");
        }
    }
}

/// Up to 1 in the suggested pass is what it was; a known cutting length still decides.
#[test]
fn only_wide_cutters_of_unknown_length_get_a_shallower_pass() {
    let mut d = doc(24.0, 24.0, mill(1.0), vec![], Op::default());
    d.material.kind = "Plywood".into();
    let pass = |dia: f64, len: f64| pipeline::suggest(&d, &Tool { cut_length: len, ..mill(dia) }).stepdown;
    assert!((pass(1.0, 0.0) - 0.75).abs() < 1e-9 && (pass(1.01, 0.0) - 0.125).abs() < 1e-9);
    assert!((pass(2.0, 0.25) - 0.25).abs() < 1e-9 && (pass(2.0, 0.1) - 0.1).abs() < 1e-9);
}

/// Every width of an upright valley: what the clearing bit leaves at the walls is never met at full depth.
#[test]
fn a_moulding_after_a_clearing_bit_meets_no_more_than_a_pass_anywhere() {
    for kind in [gcarve_core::document::ToolType::EndMill, gcarve_core::document::ToolType::BallNose] {
        for w in [0.3, 0.52, 0.55, 0.6, 0.65, 0.7, 0.8, 1.0, 1.2] {
            let mut d = doc(12.0, 10.0, Tool { kind, ..mill(0.125) }, vec![make_polyline(&[pt(1.0, 5.0), pt(9.0, 5.0)], false)], Op { kind: OpType::Flute, depth: 0.5, stepdown: 0.1, clear_tool: 1, ..Default::default() });
            d.tools.push(Tool { name: "Big".into(), ..mill(0.5) });
            d.ops[0].section = d.add(make_polyline(&[pt(0.0, 9.0), pt(0.5, 9.0), pt(0.5, 8.5), pt(0.5 + w, 8.5), pt(0.5 + w, 9.0), pt(1.0 + w, 9.0)], false), None);
            let g = pipeline::regenerate(&d);
            // the wood across the rail at one X, cell by cell
            let h = 0.004;
            let mut wood = vec![0.0f64; (3.0 / h) as usize];
            let (mut worst, mut lowest) = (0.0f64, 0.0f64);
            for tp in &g.paths[0] {
                let r = if tp.tool == 1 { 0.25 } else { 0.0625 };
                let (mut y, mut z) = (0.0, 1.0);
                for m in &tp.moves {
                    let along = m.kind != MoveType::Rapid && m.z.is_none() && m.x.is_some();
                    (y, z) = (m.y.unwrap_or(y), m.z.unwrap_or(z));
                    if !along || z > -1e-6 {
                        continue;
                    }
                    let mid = ((y - 3.5) / h) as i64;
                    for k in -((r / h) as i64) + 2..=(r / h) as i64 - 2 {
                        let u = k as f64 * h;
                        let floor = if tp.tool != 1 && kind == gcarve_core::document::ToolType::BallNose { z + r - (r * r - u * u).max(0.0).sqrt() } else { z };
                        let c = &mut wood[(mid + k) as usize];
                        worst = worst.max(if tp.tool == 1 { 0.0 } else { *c - floor });
                        *c = c.min(floor);
                    }
                    lowest = lowest.min(z);
                }
            }
            assert!(worst < 0.13, "{kind:?}, valley {w}: the finishing bit meets {worst:.3} in at once");
            assert!((lowest + 0.5).abs() < 1e-6, "{kind:?}, valley {w}: {lowest}");
        }
    }
}

#[test]
fn a_groove_beside_the_outer_ring_waits_too_and_a_slot_at_the_edge_goes_before_the_outline() {
    let m = Material { w: 12.0, h: 12.0, t: 0.75, ..Default::default() };
    let t = Tool { stepdown: 0.5, ..mill(1.0) };
    let names = |paths: Vec<Toolpath>| -> Vec<String> {
        let mut j = [Job { toolpaths: paths, board: [12.0, 12.0, 0.75], kerf: 1.0, ..job("Mill", 0.0) }];
        cam::merge_jobs(&mut j);
        j[0].toolpaths.iter().map(|t| t.name.clone()).collect()
    };
    let line = |name: &str, y0: f64, x1: f64, y1: f64, depth: f64| generate(&Op { kind: OpType::Profile, name: name.into(), side: Side::On, depth, tabs: false, ..Default::default() }, &t, &[make_polyline(&[pt(4.0, y0), pt(x1, y1)], false)], &m, None).paths;
    let pocket = generate(&Op { kind: OpType::Pocket, name: "Pocket".into(), depth: 0.25, stepover: 0.4, ..Default::default() }, &t, &[make_rect(1.0, 1.0, 9.0, 9.0)], &m, None).paths;
    assert_eq!(names([pocket, line("Groove", 1.2, 6.0, 1.2, 0.5)].concat()), ["Pocket", "Groove"]);
    let out = generate(&Op { kind: OpType::Profile, name: "Outline".into(), side: Side::Outside, depth: 0.75, tabs: false, ..Default::default() }, &t, &[make_rect(2.0, 2.0, 9.0, 9.0)], &m, None).paths;
    assert_eq!(names([out, line("Slot", 5.0, 4.0, 2.05, 0.75)].concat()).first().map(String::as_str), Some("Slot"), "the outline frees the part first");
}
