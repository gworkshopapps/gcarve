//! Code review 2026-12-23: each test is a fault found then in the written G-code.
use gcarve_core::document::{Document, Op, OpType, Relief, Tool, ToolType};
use gcarve_core::geom::make_rect;
use gcarve_core::pipeline::{self, Tiling};
use gcarve_core::postdef::{post_from_vectric_pp, post_jobs, PostDef};

fn post(id: &str) -> PostDef {
    gcarve_core::find_post(id).unwrap().clone()
}

/// Vectric's own Shapeoko post, shortened: M3 stands only in SPINDLE_ON, F only in the FIRST_ blocks.
const SHAPEOKO: &str = "POST_NAME = \"s\"\nFILE_EXTENSION = \"gcode\"\nUNITS = \"MM\"\nVAR SPINDLE_SPEED = [S|A|S|1.0]\nVAR FEED_RATE = [F|C|F|1.1]\nVAR X_POSITION = [X|C|X|1.3]\nVAR Y_POSITION = [Y|C|Y|1.3]\nVAR Z_POSITION = [Z|C|Z|1.3]\nVAR Z_HOME_POSITION = [ZH|A|Z|1.3]\nVAR ARC_CENTRE_I_INC_POSITION = [I|A|I|1.3]\nVAR ARC_CENTRE_J_INC_POSITION = [J|A|J|1.3]\nbegin HEADER\n\"T1\"\n\"G21\"\n\"G90\"\n\"G0[ZH]\"\nbegin SPINDLE_ON\n\"[S]M3\"\nbegin RAPID_MOVE\n\"G0[X][Y][Z]\"\nbegin PLUNGE_MOVE\n\"G1[X][Y][Z][F]\"\nbegin FIRST_FEED_MOVE\n\"G1[X][Y][Z][F]\"\nbegin FEED_MOVE\n\"G1[X][Y][Z]\"\nbegin CW_ARC_MOVE\n\"G2[X][Y][I][J]\"\nbegin CCW_ARC_MOVE\n\"G3[X][Y][I][J]\"\nbegin FOOTER\n\"M5\"\n\"M2\"\n";

fn bit(name: &str, d: f64, slot: i32) -> Tool {
    Tool { name: name.into(), diameter: d, feed_xy: 100.0, feed_z: 30.0, rpm: 18000, stepdown: 0.25, slot, ..Default::default() }
}

/// a board with bits A, B (own feeds) and a square per toolpath
fn doc(slots: [i32; 2]) -> Document {
    let mut d = Document::default();
    (d.material.w, d.material.h, d.material.t) = (24.0, 24.0, 0.75);
    d.material.auto_feeds = false;
    d.sync_sheet();
    d.tools = vec![bit("A", 0.25, slots[0]), bit("B", 0.125, slots[1])];
    d
}
fn profile(d: &mut Document, name: &str, tool: i32, x: f64, depth: f64) {
    let id = d.add(make_rect(x, 2.0, x + 3.0, 5.0), None);
    d.ops.push(Op { kind: OpType::Profile, name: name.into(), tool, depth, shape_ids: vec![id], ..Default::default() });
}
fn files(d: &Document, p: &PostDef) -> Vec<(String, String)> {
    pipeline::export(d, &pipeline::regenerate(d), "job", "t", 0.0, p).files.into_iter().map(|f| (f.filename, f.text)).collect()
}
/// the lines without comments
fn code(t: &str) -> Vec<String> {
    t.lines().map(|l| l.split(['(', '[', ';']).next().unwrap().trim().to_string()).filter(|l| !l.is_empty()).collect()
}
fn word(l: &str, c: char) -> Option<f64> {
    let i = l.find(c)?;
    let s: String = l[i + 1..].chars().take_while(|c| c.is_ascii_digit() || matches!(c, '.' | '-')).collect();
    s.parse().ok()
}

#[test]
fn an_uploaded_post_starts_its_spindle_and_cuts_at_the_cutting_feed() {
    let p = post_from_vectric_pp(SHAPEOKO).unwrap();
    let mut d = doc([0, 0]);
    profile(&mut d, "P", 0, 2.0, 0.2);
    let c = d.add(gcarve_core::geom::make_ellipse(12.0, 12.0, 2.0, 2.0), None);
    d.ops.push(Op { kind: OpType::Profile, name: "C".into(), tool: 0, depth: 0.2, shape_ids: vec![c], ..Default::default() });
    let t = files(&d, &p).remove(0).1;
    let l = code(&t);
    let quiet = post_from_vectric_pp(&SHAPEOKO.replace("begin SPINDLE_ON", "begin OTHER")).unwrap();
    let says = |p: &PostDef| pipeline::export(&d, &pipeline::regenerate(&d), "j", "t", 0.0, p).safety.iter().any(|s| s.contains("never switches the spindle on"));
    assert!(says(&quiet) && !says(&p));
    let on = l.iter().position(|l| l.contains("M3")).unwrap_or_else(|| panic!("the spindle never starts:\n{t}"));
    let first_cut = l.iter().position(|l| l.starts_with("G1")).unwrap();
    assert!(on < first_cut, "{t}");
    // every sideways cut runs at the cutting feed (100 in/min = 2540), every plunge at the plunge feed (762)
    let mut f = 0.0;
    let mut arcs = 0;
    for l in &l {
        f = word(l, 'F').unwrap_or(f);
        if l.starts_with("G1") || l.starts_with("G2X") || l.starts_with("G3X") {
            arcs += i32::from(!l.starts_with("G1"));
            let sideways = l.contains('X') || l.contains('Y');
            if !sideways && !l.contains('Z') {
                continue; // a bare "G1": no move
            }
            assert!((f - if sideways { 2540.0 } else { 762.0 }).abs() < 1.0, "{l} runs at F{f}\n{t}");
        }
    }
    assert!(arcs > 0, "{t}");
    for p in gcarve_core::post_library() {
        for (_, t) in files(&d, p) {
            assert!(!t.contains("{F}") && !t.contains("{f}"), "{}: a raw placeholder", p.id);
        }
    }
}

#[test]
fn a_post_whose_arcs_have_no_centre_writes_lines() {
    let p = post_from_vectric_pp(&SHAPEOKO.replace("G2[X][Y][I][J]", "G2[X][Y][IA][JA]").replace("G3[X][Y][I][J]", "G3[X][Y][Radius]")).unwrap();
    let mut d = doc([0, 0]);
    let c = d.add(gcarve_core::geom::make_ellipse(12.0, 12.0, 2.0, 2.0), None);
    d.ops.push(Op { kind: OpType::Profile, name: "C".into(), tool: 0, depth: 0.2, shape_ids: vec![c], ..Default::default() });
    let t = files(&d, &p).remove(0).1;
    assert!(!code(&t).iter().any(|l| l.starts_with("G2X") || l.starts_with("G3X") || l.starts_with("G2Y") || l.starts_with("G3Y")), "{t}");
}

/// Posts that always write every axis: the first move of a file must not name a height nobody asked for.
#[test]
fn the_first_moves_of_a_file_stay_at_the_lift_height() {
    let always = SHAPEOKO.replace("[X|C|", "[X|A|").replace("[Y|C|", "[Y|A|").replace("[Z|C|", "[Z|A|");
    let lifts = post_from_vectric_pp(&always).unwrap();
    for (p, mm) in [(lifts, 25.4), (post("kinetic-mm"), 25.4), (post("shopbot-in"), 1.0)] {
        for z_bottom in [false, true] {
            let mut d = doc([0, 0]);
            d.material.z_bottom = z_bottom;
            d.sync_sheet();
            profile(&mut d, "P", 0, 6.0, 0.2);
            let t = files(&d, &p).remove(0).1;
            let lift = (d.material.safe_z + if z_bottom { 0.75 } else { 0.0 }) * mm;
            // position by position until the first cut
            let (mut z, mut seen_xy) = (None, false);
            for l in code(&t) {
                let up = l.to_ascii_uppercase();
                if up.starts_with("G1") || up.starts_with("M3,") {
                    break;
                }
                let v: Vec<f64> = up.strip_prefix("J3,").map(|v| v.split(',').map(|v| v.trim().parse().unwrap()).collect()).unwrap_or_default();
                let (x, y) = if v.len() == 3 { (Some(v[0]), Some(v[1])) } else if up.starts_with("G0") { (word(&up, 'X'), word(&up, 'Y')) } else { (None, None) };
                let nz = if v.len() == 3 { Some(v[2]) } else if let Some(z) = up.strip_prefix("JZ,") { z.parse().ok() } else if up.starts_with("G0") { word(&up, 'Z') } else { None };
                if let Some(nz) = nz {
                    assert!(nz >= lift - 1e-3 || (z.is_some() && nz > 0.0), "{} z_bottom {z_bottom}: {l} (lift {lift})\n{t}", p.id);
                    z = Some(nz);
                }
                if x.is_some() || y.is_some() {
                    assert!(z.is_some() || p.id == "pp-s", "sideways before any lift: {l}\n{t}");
                    assert!(seen_xy || x != Some(0.0) , "{}: off to X0 Y0 first: {l}\n{t}", p.id);
                    seen_xy = true;
                }
            }
        }
    }
}

/// One program never goes on from one board to another: tiles, sheets, an inlay's plug.
#[test]
fn a_tool_change_file_holds_one_board() {
    for id in ["wincnc-atc", "grbl-m6-in"] {
        let p = post(id);
        let mut d = doc([0, 0]);
        profile(&mut d, "P", 0, 2.0, 0.2);
        profile(&mut d, "Q", 1, 14.0, 0.2);
        let g = pipeline::regenerate(&d);
        let r = pipeline::export_tiled(&d, &g, "job", "t", 0.0, &p, Some(Tiling { along_x: true, len: 12.0, overlap: 0.0 }));
        assert_eq!(r.files.len(), 2, "{id}: a file per tile");
        assert!(r.files[0].filename.contains("Tile1") && r.files[1].filename.contains("Tile2") && r.files[1].text.contains("TILE 2"), "{id}");
        // two sheets
        d.sheets.push(d.material.clone());
        assert_eq!(files(&d, &p).len(), 1, "{id}: nothing on the second sheet");
        d.set_active_sheet(1);
        profile(&mut d, "R", 0, 3.0, 0.2);
        let f = files(&d, &p);
        assert_eq!(f.len(), 2, "{id}: a file per sheet");
        // an inlay's plug, with the same bit used before and after it
        let mut d = doc([0, 0]);
        d.tools[1] = Tool { kind: ToolType::VBit, angle: 90.0, diameter: 0.5, ..bit("V", 0.5, 0) };
        profile(&mut d, "P", 1, 2.0, 0.1);
        let s = d.add(make_rect(8.0, 8.0, 12.0, 12.0), None);
        d.ops.push(Op { kind: OpType::Inlay, name: "I".into(), tool: 1, depth: 0.2, flat_depth: 0.15, glue_gap: 0.02, inlay_margin: 0.5, shape_ids: vec![s], ..Default::default() });
        profile(&mut d, "Q", 1, 14.0, 0.1);
        let f = files(&d, &p);
        let plug: Vec<_> = f.iter().filter(|(_, t)| t.contains("SECOND board")).collect();
        assert_eq!(plug.len(), 1, "{id}: {:?}", f.iter().map(|f| &f.0).collect::<Vec<_>>());
        let mut names: Vec<_> = f.iter().map(|f| f.0.clone()).collect();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), f.len(), "{id}: a file would overwrite another");
    }
}

#[test]
fn every_bit_has_one_number_of_its_own() {
    let nums = |d: &Document| -> Vec<i32> {
        let t = files(d, &post("wincnc-atc")).remove(0).1;
        code(&t).iter().filter(|l| l.contains("M6")).map(|l| word(l, 'T').unwrap() as i32).collect()
    };
    // a bit in slot 2 and one without: never both T2
    let mut d = doc([2, 0]);
    profile(&mut d, "P", 0, 2.0, 0.2);
    profile(&mut d, "Q", 1, 8.0, 0.2);
    let n = nums(&d);
    assert!(n[0] == 2 && n[1] != 2, "{n:?}");
    // A, B, A: the first bit keeps its number
    let mut d = doc([0, 0]);
    profile(&mut d, "P", 0, 2.0, 0.2);
    profile(&mut d, "Q", 1, 8.0, 0.2);
    profile(&mut d, "R", 0, 14.0, 0.2);
    let g = pipeline::regenerate(&d);
    assert_eq!(nums(&d), [1, 2, 1]);
    let html = pipeline::setup_sheet(&d, &g, "p", "t", 0.0, &post("wincnc-atc"), &[], &mut |_, _| None);
    assert!(!html.contains("T3"), "the setup sheet numbers them the same");
}

#[test]
fn toolpaths_without_vectors_keep_to_their_sheet() {
    let mut d = doc([0, 0]);
    d.sheets.push(d.material.clone());
    d.ops.push(Op { kind: OpType::Imported, name: "I".into(), tool: 0, sheet_scope: 0, gcode: "G0 X1 Y1 Z0.5\nG1 X1 Y1 Z-0.1 F30\nG1 X5 Y1 Z-0.1 F100\nG0 X5 Y1 Z0.5\n".into(), ..Default::default() });
    d.reliefs.push(Relief { id: 1, nx: 2, ny: 2, height: vec![0.0, 1.0, 1.0, 0.0], x: 1.0, y: 1.0, w: 2.0, h: 2.0, depth: 0.2, ..Default::default() });
    d.ops.push(Op { kind: OpType::Relief, name: "M".into(), relief: 1, tool: 0, sheet_scope: 0, stepover: 0.4, ..Default::default() });
    let g = pipeline::regenerate(&d);
    assert!(g.paths.iter().all(|p| !p.is_empty()), "{:?}", g.warnings);
    d.set_active_sheet(1);
    let g = pipeline::regenerate(&d);
    assert!(g.paths.iter().all(Vec::is_empty) && g.warnings.is_empty(), "{:?}", g.warnings);
}

#[test]
fn each_sheets_files_use_its_own_materials_speeds() {
    let mut d = doc([0, 0]);
    d.material.auto_feeds = true;
    d.material.kind = "Plywood".into();
    d.sync_sheet();
    profile(&mut d, "P", 0, 2.0, 0.2);
    let mut al = d.material.clone();
    al.kind = "Aluminum".into();
    d.sheets.push(al);
    d.set_active_sheet(1);
    profile(&mut d, "Q", 0, 2.0, 0.05);
    let mut seen = Vec::new();
    for open in [0, 1] {
        d.set_active_sheet(open);
        seen.push(files(&d, &post("grbl-in")));
    }
    assert_eq!(seen[0], seen[1], "the files depend on which sheet is open");
}

/// After a bit change the first move sideways comes after a lift: the bit was just touched off on the board.
#[test]
fn a_new_bit_lifts_before_it_goes_sideways() {
    let mut d = doc([0, 0]);
    profile(&mut d, "P", 0, 2.0, 0.2);
    profile(&mut d, "Q", 1, 8.0, 0.2);
    for p in gcarve_core::post_library().iter().filter(|p| !p.tool_change.is_empty() && p.plasma.is_empty()) {
        if p.id == "twotrees-ed1-mm" {
            continue; // the maker's own change block goes home (X0 Y0) after its M6
        }
        for (_, t) in files(&d, p) {
            let l = code(&t);
            for (i, _) in l.iter().enumerate().filter(|(_, l)| l.contains("M6") || l.contains("M06")) {
                for m in &l[i + 1..] {
                    let axis = |c: char| m.char_indices().any(|(k, x)| x == c && m[k + 1..].starts_with(|n: char| n.is_ascii_digit() || n == '-' || n == '.'));
                    if axis('Z') {
                        break;
                    }
                    assert!(!axis('X') && !axis('Y'), "{}: {m}\n{t}", p.id);
                }
            }
        }
    }
}

#[test]
fn a_ghost_run_never_spins_with_compact_posts_either() {
    let p = post_from_vectric_pp(&SHAPEOKO.replace("\"[S]M3\"", "\"N120[S]M03\"").replace("\"M5\"\n\"M2\"", "\"N90 M30\"")).unwrap();
    let mut d = doc([0, 0]);
    profile(&mut d, "P", 0, 2.0, 0.2);
    let g = pipeline::regenerate(&d);
    let r = pipeline::export_tiled_with(&d, &g, "job", "t", 0.0, &p, None, true);
    assert!(!r.files[0].text.contains("M03"), "{}", r.files[0].text);
    let t = &pipeline::export(&d, &g, "job", "t", 0.0, &p).files[0].text;
    assert!(t.contains("M03") && t.find("M5").unwrap() < t.find("M30").unwrap(), "{t}");
}

#[test]
fn an_offset_named_in_a_comment_is_no_offset() {
    let mut p = post("mach3-mm");
    p.header = "(uses G54 as set)\n".to_string() + &p.header;
    let mut d = doc([0, 0]);
    d.material.fixture = 56;
    d.sync_sheet();
    profile(&mut d, "P", 0, 2.0, 0.2);
    let t = files(&d, &p).remove(0).1;
    assert!(code(&t).iter().any(|l| l.contains("G56")), "{t}");
}

#[test]
fn tool_changes_are_read_without_spaces_and_a_preselected_bit_is_the_next_one() {
    let m = Default::default();
    let read = |s: &str| gcarve_core::gimport::read_program(s, "f", &m).sections.iter().map(|s| s.tnum).collect::<Vec<_>>();
    let cut = |x: f64| format!("G0 X{x} Y0 Z0.5\nG1 Z-0.1 F30\nG1 X{} F100\nG0 Z0.5\n", x + 1.0);
    assert_eq!(read(&format!("G20 G90\nT1M6\n{}T2M6\n{}M30\n", cut(0.0), cut(4.0))), [1, 2]);
    assert_eq!(read(&format!("G20 G90\nM6T1\n{}N50M6T2\n{}M30\n", cut(0.0), cut(4.0))), [1, 2]);
    assert_eq!(read(&format!("G20 G90\nT1 M06\nT2\n{}T2 M06\nT1\n{}M30\n", cut(0.0), cut(4.0))), [1, 2]);
    assert_eq!(read(&format!("G20 G90\nT1\n{}T2\n{}M30\n", cut(0.0), cut(4.0))), [1, 2], "no M6 at all: the T is the change");
}

/// An imported program is split where its feed changes, in the middle of a cut: merging must not send the bit
/// through the wood between the pieces, and the check must not call a piece's start a rapid.
#[test]
fn merged_imports_never_rapid_through_the_wood() {
    let mut d = doc([0, 0]);
    d.material.merge = true;
    d.sync_sheet();
    let g = "G0 X1 Y1 Z0.5\nG1 X1 Y1 Z-0.2 F30\nG1 X2 Y1 Z-0.2 F40\nG1 X9 Y1 Z-0.2 F100\nG1 X9 Y5 Z-0.2 F40\nG0 X9 Y5 Z1\n";
    d.ops.push(Op { kind: OpType::Imported, name: "I".into(), tool: 0, gcode: g.into(), ..Default::default() });
    profile(&mut d, "P", 0, 3.0, 0.1);
    let r = pipeline::export(&d, &pipeline::regenerate(&d), "job", "t", 0.0, &post("grbl-in"));
    assert!(!r.safety.iter().any(|s| s.contains("rapid sideways")), "{:?}", r.safety);
    let p = gcarve_core::gcode::parse_program(&r.files[0].text, 400.0);
    for m in p.motions.iter().filter(|m| m.kind == gcarve_core::job::MoveType::Rapid && !m.machine_coords) {
        let sideways = (m.to.x - m.from.x).hypot(m.to.y - m.from.y) > 1e-6;
        assert!(!sideways || m.from.z.min(m.to.z) >= 0.0, "{m:?}\n{}", r.files[0].text);
    }
}

/// VCarve's files start "G0 X Y", then "G0 Z0.8": the first line names no height, so none may be made up.
#[test]
fn an_import_does_not_start_at_the_table() {
    let mut d = doc([0, 0]);
    d.material.z_bottom = true;
    d.sync_sheet();
    let text = "G90 G20\nG0 X1 Y1\nG0 Z1.5\nG1 Z0.6 F30\nG1 X5 F100\nG0 Z1.5\nM30\n";
    for _ in 0..2 {
        let p = gcarve_core::gimport::read_program(text, "f", &d.material);
        d.ops.push(Op { kind: OpType::Imported, name: "I".into(), tool: 0, gcode: p.sections[0].gcode.clone(), ..Default::default() });
    }
    let t = files(&d, &post("grbl-in")).remove(0).1;
    let zs: Vec<f64> = code(&t).iter().filter(|l| l.starts_with("G0")).filter_map(|l| word(l, 'Z')).collect();
    assert!(zs.iter().all(|z| *z > 0.75), "a rapid down to the table: {zs:?}\n{t}");
}

#[test]
fn jobs_posted_one_by_one_stay_as_they_were() {
    // the slots survive a round trip through the engine used by GCarve Control
    let j = gcarve_core::job::Job { slot: 7, filename: "a".into(), ..Default::default() };
    assert!(post_jobs(&[j], &post("grbl-m6-in"))[0].text.contains("T7"));
}
