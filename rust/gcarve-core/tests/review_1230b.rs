//! Review of 2026-12-30, second part: uploaded Vectric posts, imported G-code, Follow the surface.
use gcarve_core::document::{Document, Material, Tool};
use gcarve_core::gcode::parse_program;
use gcarve_core::gimport::{apply_import, read_program, ImportedProgram};
use gcarve_core::heightmap::{level_program, HeightMap};
use gcarve_core::job::{Job, Move, MoveType, Toolpath};
use gcarve_core::pipeline;
use gcarve_core::postdef::{post_from_vectric_pp, post_jobs, style_faults};
use gcarve_core::sim::simulate;

fn arc(kind: MoveType, x: f64, y: f64, i: f64, j: f64) -> Move {
    Move { kind, x: Some(x), y: Some(y), z: None, i, j }
}
/// a plunge, a line, a quarter arc, a line, and again after the arc a deeper plunge
fn job(rpm: i32) -> Job {
    let moves = vec![
        Move::rapid(Some(0.0), Some(0.0), Some(0.2)),
        Move::linear(None, None, Some(-0.4)),
        Move::linear(Some(1.0), Some(0.0), None),
        arc(MoveType::ArcCcw, 2.0, 1.0, 0.0, 1.0),
        Move::linear(Some(2.0), Some(3.0), None),
        arc(MoveType::ArcCcw, 1.0, 4.0, -1.0, 0.0),
        Move::linear(None, None, Some(-0.6)),
        Move::linear(Some(0.0), Some(4.0), None),
        Move::rapid(None, None, Some(0.2)),
    ];
    let tp = Toolpath { name: "Cut".into(), feed_xy: 100.0, feed_z: 50.0, moves, ..Default::default() };
    Job { filename: "part".into(), tool: "End Mill (0.25 inch)".into(), rpm, toolpaths: vec![tp], safe_z: 0.8, ..Default::default() }
}
fn posted(pp: &str) -> String {
    let d = post_from_vectric_pp(&format!("POST_NAME = \"T\"\nFILE_EXTENSION = \"nc\"\nUNITS = \"INCHES\"\n{pp}")).unwrap();
    post_jobs(&[job(18000)], &d)[0].text.clone()
}
const VARS: &str = "VAR X_POSITION = [X|C|X|1.4]\nVAR Y_POSITION = [Y|C|Y|1.4]\nVAR Z_POSITION = [Z|C|Z|1.4]\nVAR ARC_CENTRE_I_INC_POSITION = [I|A|I|1.4]\nVAR ARC_CENTRE_J_INC_POSITION = [J|A|J|1.4]\nVAR FEED_RATE = [F|C|F|1.1]\nVAR SPINDLE_SPEED = [S|A|S|1.0]\n";

/// 150 of Vectric's 824 posts write G1 only in the first feed move: after an arc the control was still in G2 / G3.
#[test]
fn a_line_after_an_arc_says_that_it_is_a_line() {
    let t = posted(&format!("{VARS}begin HEADER\n\"[S]M3\"\nbegin RAPID_MOVE\n\"G0[X][Y][Z]\"\nbegin FIRST_FEED_MOVE\n\"G1[X][Y][Z][F]\"\nbegin FEED_MOVE\n\"[X][Y][Z]\"\nbegin CW_ARC_MOVE\n\"G2[X][Y][I][J][F]\"\nbegin CCW_ARC_MOVE\n\"G3[X][Y][I][J][F]\"\nbegin FOOTER\n\"M5\"\n\"M30\"\n"));
    let p = parse_program(&t, 400.0);
    let kinds: Vec<_> = p.motions.iter().filter(|m| m.from.z < 0.0 || m.to.z < 0.0).map(|m| m.kind).collect();
    use MoveType::{ArcCcw as A, Linear as L, Rapid as R};
    assert_eq!((p.errors.len(), kinds), (0, vec![L, L, A, L, A, L, L, R]), "{:?}\n{t}", p.errors);
}
/// three posts name G2 / G3 only in the first arc move
#[test]
fn an_arc_after_a_line_says_that_it_is_an_arc() {
    let t = posted(&format!("{VARS}begin HEADER\n\"[S]M3\"\nbegin RAPID_MOVE\n\"G0[X][Y][Z]\"\nbegin FEED_MOVE\n\"G1[X][Y][Z][F]\"\nbegin FIRST_CW_ARC_MOVE\n\"G2[X][Y][I][J][F]\"\nbegin CW_ARC_MOVE\n\"[X][Y][I][J][F]\"\nbegin FIRST_CCW_ARC_MOVE\n\"G3[X][Y][I][J][F]\"\nbegin CCW_ARC_MOVE\n\"[X][Y][I][J][F]\"\nbegin FOOTER\n\"M5\"\n\"M30\"\n"));
    let arcs = parse_program(&t, 400.0).motions.iter().filter(|m| m.kind == MoveType::ArcCcw).count();
    assert_eq!(arcs, 2, "{t}");
}

/// From Vectric's own "CAMaster Single Tool INCH": the feeds stand in the header, the comments in [91] [93].
#[test]
fn a_feed_in_the_header_and_coded_brackets_come_through() {
    let t = posted(&format!("{}begin HEADER\n\" F[FC] XY [91]SET XY FEEDRATE[93]\"\n\" F[FP] Z\"\n\" G53 Z0 [91]LIFT Z TO TOP[93]\"\n\"[40][TOOLNAME][41]\"\n\" S[S] M3\"\nbegin RAPID_MOVE\n\" G0 [X] [Y] [Z]\"\nbegin FEED_MOVE\n\" G1 [X] [Y] [Z]\"\nbegin FOOTER\n\" M5\"\n", VARS.replace("[F|C|F|1.1]", "[F|A|F|1.1]").replace("[S|A|S|1.0]", "[S|A||1.0]")));
    for want in ["F100.0 XY", "F50.0 Z", "[SET XY FEEDRATE]", "G53 Z0 [LIFT Z TO TOP]", "(End Mill"] {
        assert!(t.contains(want), "{want} is missing in\n{t}");
    }
}

/// A bit called "End Mill (0.25 inch)" ends a comment early wherever the comment stands; Z written as Y (Centauro).
#[test]
fn a_name_stays_in_its_comment_and_every_axis_has_its_own_letter() {
    let t = posted(&format!("{VARS}begin HEADER\n\"N10 T1 ([TOOLNAME])\"\n\"'[40]Tool = [TOOLNAME][41]\"\n\"[S]M3\"\nbegin FOOTER\n\"M5\"\n"));
    assert!(t.contains("(End Mill 0.25 inch)") && t.contains("(Tool = End Mill 0.25 inch)"), "{t}");
    assert!(post_from_vectric_pp(&format!("POST_NAME = \"T\"\n{}begin FEED_MOVE\n\"G1[X][Y][Z][F]\"\n", VARS.replace("[Z|C|Z|1.4]", "[Z|C| Y |1.4]"))).is_err());
    // an axis with a letter of its own (ShopSabre's W)
    assert!(posted(&format!("{}begin FEED_MOVE\n\"G1[X][Y][Z][F]\"\n", VARS.replace("[Z|C|Z|1.4]", "[Z|C|W|1.4]"))).contains("W-0.4000"));
}

/// "+1,3": the decimals behind a comma were not read, and every depth went to whole units. Refused is right as well.
#[test]
fn a_decimal_comma_in_the_format_never_rounds_to_whole_units() {
    let pp = format!("POST_NAME = \"T\"\nFILE_EXTENSION = \"h\"\nUNITS = \"MM\"\n{}begin FEED_MOVE\n\"L[X][Y][Z][F]\"\n", VARS.replace("|1.4]", "|+1,3]"));
    if let Ok(d) = post_from_vectric_pp(&pp) {
        assert!(d.decimals >= 3, "{}", d.decimals);
    }
}

/// S in thousands (Fanuc 15, Anderson, Masterwood)
#[test]
fn a_spindle_factor_is_used_or_the_post_refused() {
    let pp = format!("POST_NAME = \"T\"\nFILE_EXTENSION = \"nc\"\nUNITS = \"INCHES\"\n{}begin HEADER\n\"[S] M3\"\nbegin FOOTER\n\"M5\"\n", VARS.replace("[S|A|S|1.0]", "[S|A|S|1.0|0.001]"));
    if let Ok(d) = post_from_vectric_pp(&pp) {
        let t = post_jobs(&[job(18000)], &d)[0].text.clone();
        assert!(t.contains("S18 M3"), "{t}");
    }
}

fn read(t: &str) -> ImportedProgram {
    read_program(t, "p", &Material { w: 12.0, h: 12.0, t: 0.75, ..Default::default() })
}
/// every move of the drawing's toolpaths one after the other, as one job runs them
fn as_cut(text: &str, sections: usize) -> Vec<Move> {
    let mut d = Document::default();
    d.material = Material { w: 12.0, h: 12.0, t: 0.75, auto_feeds: false, ..Default::default() };
    d.tools = vec![Tool { name: "Mill".into(), diameter: 0.25, ..Default::default() }];
    d.sync_sheet();
    apply_import(&mut d, text, "p", &vec![Some(0); sections], false, false);
    assert_eq!(d.ops.len(), sections);
    pipeline::regenerate(&d).paths.iter().flatten().flat_map(|t| t.moves.clone()).collect()
}
fn no_rapid_in_the_wood(moves: &[Move]) {
    let (mut x, mut y, mut z) = (None, None, 1.0);
    for m in moves {
        let nz = m.z.unwrap_or(z);
        let sideways = m.x.is_some_and(|v| x.is_none_or(|x: f64| (x - v).abs() > 1e-6)) || m.y.is_some_and(|v| y.is_none_or(|y: f64| (y - v).abs() > 1e-6));
        assert!(m.kind != MoveType::Rapid || !sideways || f64::min(z, nz) > -1e-6, "a rapid from Z{z} to {m:?}\n{moves:?}");
        (x, y, z) = (m.x.or(x), m.y.or(y), nz);
    }
}

#[test]
fn a_file_that_goes_home_from_the_cut_lifts_when_it_is_cut_again() {
    let two = |home: &str, next: &str| format!("G20 G90\nT1 M6\nS18000 M3\nG0 X1 Y1 Z0.5\nG1 Z-0.25 F20\nG1 X3 F60\n{home}\n{next}\nG0 X5 Y5\nG0 Z0.2\nG1 Z-0.25 F20\nG1 X7 F60\nG0 Z0.5\n");
    no_rapid_in_the_wood(&as_cut(&two("G91 G28 Z0\nG90", "T2 M6"), 2));
    no_rapid_in_the_wood(&as_cut(&two("G53 G0 Z0", "T2 M6"), 2));
    no_rapid_in_the_wood(&as_cut(&two("G28 Z0", ""), 1));
    // the last section ends at home: what follows it with the same bit starts from there
    let t = two("G53 G0 Z0", "T2 M6").replace("G1 X7 F60\nG0 Z0.5\n", "G1 X7 F60\nG91 G28 Z0\nG90\n");
    let m = as_cut(&t, 2);
    assert!(m.iter().rev().find_map(|m| m.z).unwrap() > 0.0, "left in the wood: {:?}", m.last());
}

#[test]
fn a_word_that_is_not_run_never_takes_the_units_with_it() {
    let p = read("G21 G90 G91.1 G64 G40\nG0 Z3\nG0 X0 Y0\nG1 Z-1 F300\nG1 X50 F1000\nG0 Z3\n");
    assert!((p.sections[0].min_z + 1.0 / 25.4).abs() < 1e-4 && p.errors.is_empty(), "{} {:?}", p.sections[0].min_z, p.errors);
    // absolute centres, another plane, radius arcs: read right, or the file is refused; never cut as something else
    for t in ["G20 G90 G90.1\nG0 Z0.2\nG0 X1 Y1\nG1 Z-0.1 F20\nG3 X3 Y1 I2 J1 F30\nG0 Z0.2\n", "G20 G90\nG0 Z0.2\nG0 X1 Y1\nG1 Z-0.1 F20\nG18 G3 X2 Z-0.3 I0.5 K0 F30\nG1 X4\nG0 Z0.2\n", "G20 G90\nG0 Z0.2\nG0 X1 Y1\nG1 Z-0.1 F20\nG2 X3 Y1 R1 F30\nG1 X4\nG0 Z0.2\n", "G20 G90\nG18\nG0 Z0.2\nG0 X1 Y1\nG1 Z-0.1 F20\nG3 X2 Y1 I0.5 J0 F30\nG0 Z0.2\n"] {
        let p = read(t);
        assert!(!p.blocked.is_empty(), "{t}{:?}", p.errors);
    }
}

#[test]
fn a_section_takes_its_own_bit_and_speed() {
    let p = read("G20 G90\n(1/4 End Mill)\nT1 M6\nG0 X0 Y0 Z0.5 S18000 M3\nG1 Z-0.1 F20\nG1 X2 F60\nG0 Z0.5\nT2 M6 (1/8 SPIRAL)\nG0 X0 Y3\nG1 Z-0.1 F20 S9000\nG1 X2 F60\nG0 Z0.5\n");
    assert_eq!(p.sections.len(), 2);
    assert_ne!(p.sections[1].tool_text, p.sections[0].tool_text);
    let p = read("G20 G90\nG0 Z0.8\nG0 X0 Y0 S8000 M3\nG1 Z-0.1 F20\nG1 X4 F60\nG0 Z0.8\n");
    assert_eq!(p.sections[0].rpm, 8000.0);
}

#[test]
fn an_imported_arc_is_simulated_and_checked_as_an_arc() {
    let mut d = Document::default();
    d.material = Material { w: 8.0, h: 8.0, t: 0.75, auto_feeds: false, ..Default::default() };
    d.tools = vec![Tool { name: "Mill".into(), diameter: 0.25, ..Default::default() }];
    d.sync_sheet();
    apply_import(&mut d, "G20 G90\nG0 Z0.2\nG0 X1 Y3\nG1 Z-0.25 F20\nG2 X5 Y3 I2 J0 F60\nG0 Z0.2\nG0 X7 Y1\nG1 Z0 F20\nG3 X7 Y1 Z-0.2 I-0.5 J0 F60\nG0 Z0.2\n", "p", &[Some(0)], false, false);
    let paths = pipeline::regenerate(&d).paths;
    let sim: Vec<_> = paths[0].iter().map(|t| (t, &d.tools[0])).collect();
    let hf = simulate(&sim, &d.material, 400_000);
    assert!(hf.sample(3.0, 5.0) > 0.2 && hf.sample(3.0, 3.0) < 0.01, "{} {}", hf.sample(3.0, 5.0), hf.sample(3.0, 3.0));
    // the helix goes down evenly
    let early = paths[0].iter().flat_map(|t| &t.moves).filter(|m| m.kind != MoveType::Rapid && m.y.is_some_and(|y| y > 1.0 && y < 1.1) && m.x.is_some_and(|x| x > 6.9)).filter_map(|m| m.z).fold(0.0, f64::min);
    assert!(early > -0.03, "{early}");
    // a whole circle that names only its centre
    let p = read("G20 G90\nG0 X1 Y1 Z0.2\nG1 Z-0.1 F20\nG3 I-0.5 J0 F30\nG0 Z0.2\n");
    assert!(p.sections[0].cut_length > 3.0, "{}", p.sections[0].cut_length);
}

#[test]
fn a_stop_or_a_moved_zero_in_the_file_is_not_passed_over() {
    let cut = "G0 X1 Y1\nG1 Z-0.1 F20\nG1 X2 F60\nG0 Z0.5\n";
    let p = read(&format!("G20 G90\nG0 Z0.5\nM3 S9000\n{cut}M5\nM0 (Insert 1/8 End Mill)\nM3\n{cut}"));
    assert!(p.sections.len() == 2 || !p.blocked.is_empty() || !p.errors.is_empty(), "{:?}", p.sections.len());
    let p = read(&format!("G20 G90\nG0 Z0.5\nM3 S9000\n{cut}G0 X6 Y0\nG92 X0 Y0\n{cut}"));
    let max_x = p.sections.iter().flat_map(|s| parse_program(&s.gcode, 400.0).motions).map(|m| m.to.x).fold(0.0, f64::max);
    assert!(max_x > 7.9 || !p.blocked.is_empty(), "both on one spot: {:?}", p.errors);
}

fn map(z: [f64; 6]) -> HeightMap {
    HeightMap { x0: 0.0, y0: 0.0, dx: 2.0, dy: 2.0, nx: 3, ny: 2, z: z.to_vec() }
}
#[test]
fn a_leveled_program_never_takes_an_old_height_after_a_machine_lift() {
    let out = level_program(&parse_program("G90 G20\nG0 X0 Y0 Z0.2\nG1 Z-0.02 F20\nG1 X4 F60\nG53 G0 Z0\nG0 X0 Y2\nG0 Z0.2\nG1 Z-0.02\nG53 G0 X0 Y0\nG0 Z0.2\n", 400.0), &map([0.0; 6]), 0.5).unwrap();
    assert!(!out.iter().any(|l| l.starts_with("G0") && l.contains("Z-")), "{}", out.join("\n"));
    let i = out.iter().position(|l| l == "G53 G0 X0 Y0").unwrap();
    assert!(!out[i + 1].contains('X') && !out[i + 1].contains('Y'), "{}", out[i + 1]);
}
#[test]
fn a_rapid_over_a_crown_stays_above_it() {
    let m = map([0.0, 0.1, 0.0, 0.0, 0.1, 0.0]);
    let out = level_program(&parse_program("G90 G20\nG0 X0 Y1 Z0.04\nG0 X4\nG1 Z-0.02 F20\nG1 X3 F60\n", 400.0), &m, 0.5).unwrap();
    let p = parse_program(&(out.join("\n") + "\n"), 400.0);
    for g in p.motions.iter().filter(|g| g.kind == MoveType::Rapid && g.from.z > 0.0) {
        for k in 0..=50 {
            let t = f64::from(k) / 50.0;
            let (x, y, z) = (g.from.x + (g.to.x - g.from.x) * t, g.from.y + (g.to.y - g.from.y) * t, g.from.z + (g.to.z - g.from.z) * t);
            assert!(z >= m.at(x, y) - 1e-6, "{z} at x {x}, the board is at {}\n{}", m.at(x, y), out.join("\n"));
        }
    }
}

/// What is said at export about a style of the user's own.
#[test]
fn a_style_that_writes_something_else_is_said_at_export() {
    use gcarve_core::document::{Op, OpType, Shape, Side};
    let mut d = Document::default();
    d.material = Material { w: 12.0, h: 12.0, t: 0.75, auto_feeds: false, ..Default::default() };
    d.tools = vec![Tool { name: "Mill".into(), diameter: 0.25, stepdown: 0.25, feed_xy: 100.0, feed_z: 30.0, rpm: 16000, ..Default::default() }];
    d.shapes = vec![Shape { id: 1, c: gcarve_core::geom::make_rect(2.0, 2.0, 6.0, 6.0), ..Default::default() }];
    d.ops = vec![Op { kind: OpType::Profile, name: "P".into(), side: Side::On, depth: 0.1, shape_ids: vec![1], ..Default::default() }];
    d.sync_sheet();
    let gen = pipeline::regenerate(&d);
    let said = |p: &gcarve_core::postdef::PostDef| pipeline::export(&d, &gen, "p", "t", 0.0, p).safety.into_iter().filter(|s| s.contains("G-code style")).collect::<Vec<_>>();
    let pp = |feed: &str| format!("POST_NAME = \"T\"\nFILE_EXTENSION = \"nc\"\nUNITS = \"INCHES\"\n{VARS}begin HEADER\n\"[S]M3\"\nbegin RAPID_MOVE\n\"G0[X][Y][Z]\"\nbegin FEED_MOVE\n\"G1[X][Y][Z]{feed}\"\nbegin FOOTER\n\"M5\"\n\"M30\"\n");
    let good = post_from_vectric_pp(&pp("[F]")).unwrap();
    assert!(said(&good).is_empty(), "{:?}", said(&good));
    // kept as it was translated before: also after it went through the file it is kept in
    let old = gcarve_core::postdef::post_from_json(&gcarve_core::postdef::post_to_json(&good).replace("\"translated\": 1", "\"translated\": 0")).unwrap();
    assert!(said(&old).len() == 1 && said(&old)[0].contains("Upload the .pp file again"), "{:?}", said(&old));
    let kept = gcarve_core::postdef::post_from_json(&gcarve_core::postdef::post_to_json(&good)).unwrap();
    assert!(said(&kept).is_empty());
    let none = post_from_vectric_pp(&pp("")).unwrap();
    assert!(said(&none).len() == 1 && said(&none)[0].contains("no feed rate"), "{:?}", said(&none));
    for p in gcarve_core::postdef::post_library().iter().filter(|p| p.plasma.is_empty()) {
        assert!(said(p).is_empty(), "{}: {:?}", p.id, said(p));
    }
}

/// A file GCarve would cut differently is not taken in.
#[test]
fn a_blocked_file_adds_nothing() {
    let mut d = Document::default();
    let said = apply_import(&mut d, "G20 G90\nG0 Z0.2\nG0 X1 Y1\nG1 Z-0.1 F20\nG2 X3 Y1 R1 F30\nG0 Z0.2\n", "part", &[None], false, false);
    assert!(d.ops.is_empty() && said.contains("not imported") && said.contains("line 5"), "{said}");
}

// ---- what a fresh reviewer found in the fixes above ----

#[test]
fn a_tool_change_names_the_new_bits_feeds() {
    let d = post_from_vectric_pp(&format!("POST_NAME = \"T\"\nFILE_EXTENSION = \"tap\"\nUNITS = \"INCHES\"\n{VARS}begin HEADER\n\"G90\"\nbegin TOOLCHANGE\n\"([TOOLPATH_NAME]) T[T] M6\"\n\"[S] M3\"\n\"F[FC] XY\"\n\"F[FP] Z\"\nbegin FEED_MOVE\n\"G1 [X] [Y] [Z]\"\nbegin FOOTER\n\"M5\"\n")).unwrap();
    let (a, mut b) = (job(18000), job(9000));
    b.tool = "Small".into();
    b.toolpaths[0].name = "Fine".into();
    (b.toolpaths[0].feed_xy, b.toolpaths[0].feed_z) = (30.0, 10.0);
    let t = post_jobs(&[a, b], &d)[0].text.clone();
    assert!(!t.contains("(Cut) T2"), "the toolpath before the change is named: {t}");
    let second = &t[t.find("T2 M6").unwrap()..];
    assert!(second.contains("F30.0 XY") && second.contains("F10.0 Z"), "{second}");
}

#[test]
fn a_mode_on_its_own_line_blocks_as_well() {
    for m in ["G90.1", "G54.1 P2", "G59.1", "G68 R45", "G16", "M98 P100", "G18", "G52 X1", "G92.3", "G5 P1"] {
        let p = read(&format!("G20 G90\n{m}\nG0 Z0.2\nG0 X1 Y1\nG1 Z-0.1 F20\nG1 X2 F30\nG0 Z0.2\n"));
        assert!(!p.blocked.is_empty(), "{m}: {:?}", p.errors);
    }
}

#[test]
fn a_new_zero_counts_as_far_as_it_is_one() {
    // another bit touched off: the depths are what the file says
    let p = read("G20 G90\nG0 Z0.2\nG0 X1 Y1\nG1 Z-0.1 F20\nG1 X2 F60\nG0 Z0.2\nM5\nM0 (1/8 end mill)\nG92 Z0.5\nM3 S9000\nG0 Z0.5\nG0 X1 Y3\nG1 Z-0.1 F20\nG1 X2 F60\nG0 Z0.5\n");
    assert!(p.blocked.is_empty() && p.sections.iter().all(|s| (s.min_z + 0.1).abs() < 1e-6), "{:?} {:?}", p.blocked, p.sections.iter().map(|s| s.min_z).collect::<Vec<_>>());
    // … and moved sideways too: nobody can tell a touch-off at the corner from a shift
    for lift in ["G0 Z0.2", "G53 G0 Z0"] {
        let p = read(&format!("G20 G90\nG0 Z0.2\nG0 X1 Y1\nG1 Z-0.1 F20\nG1 X2 F60\n{lift}\nM5\nM0 (1/8 end mill)\nG92 X0 Y0 Z0\nM3 S9000\nG0 Z0.5\nG0 X1 Y3\nG1 Z-0.1 F20\nG1 X2 F60\nG0 Z0.5\n"));
        assert!(!p.blocked.is_empty(), "{lift}");
    }
    // the rest of such a line counts
    for l in ["G17 G21 G40 G90 G92.1", "G21 G90 G52 X0 Y0", "G21 G90 G28 Z0", "G21 G91 G30 Z0\nG90", "G21 G90 SUPA G0 Z0"] {
        let p = read(&format!("{l}\nG0 Z5\nG0 X10 Y10\nG1 Z-1 F300\nG1 X40 F1000\nG0 Z5\n"));
        assert!(p.blocked.is_empty() && (p.sections[0].min_z + 1.0 / 25.4).abs() < 1e-4, "{l}: {} {:?}", p.sections[0].min_z, p.blocked);
    }
    // taken back
    for off in ["G92.1", "G92.2", "G92.1 X0 Y0 Z0"] {
        let p = read(&format!("G20 G90\nG0 Z0.5\nG0 X6 Y0\nG92 X0 Y0\nG1 Z-0.1 F20\nG1 X1 F60\nG0 Z0.5\n{off}\nG0 X0 Y5\nG1 Z-0.1 F20\nG1 X1\nG0 Z0.5\n"));
        let cuts: Vec<f64> = p.sections.iter().flat_map(|s| parse_program(&s.gcode, 400.0).motions).filter(|m| m.kind == MoveType::Linear).map(|m| m.to.x).collect();
        assert!(p.blocked.is_empty() && cuts.contains(&7.0) && (cuts.last().unwrap() - 1.0).abs() < 1e-6, "{off} {cuts:?} {:?}", p.blocked);
        assert_eq!(cuts.len(), 4, "{off} is no move: {cuts:?}");
    }
}

#[test]
fn a_zero_axis_and_an_m_word_on_the_way_home_are_harmless() {
    let file = |first: &str, home: &str| read(&format!("G20 G90\nG0 Z0.5\n{first}\nG1 Z-0.1 F20\nG1 X2 F60\nG0 Z0.5\n{home}\nG90\nM30\n"));
    for (first, home) in [("G0 G90 G54 X1 Y1 A0. S5000 M3", "G91 G28 Z0"), ("G0 X1 Y1", "G91 G28 Z0 M19"), ("G0 X1 Y1", "/N640 G28"), ("G0 X1 Y1", "G90 G08 P0"), ("G17 G61.1\nG0 X1 Y1", "G90 G40 G49 H0 M25"), ("G187 P1 E0.005\nG0 X1 Y1", "M95")] {
        let p = file(first, home);
        assert!(p.blocked.is_empty() && (p.sections[0].min_z + 0.1).abs() < 1e-9, "{first} / {home}: {:?}", p.blocked);
    }
    for (first, home) in [("G0 X1 Y1 A90", "G28"), ("G0 X1 Y1", "M98 P1000"), ("G0 X1 Y1", "G90 M98 P1000"), ("M92 X80 Y80\nG0 X1 Y1", "G28"), ("G0 X1 Y1", "G27 X0 Y0")] {
        assert!(!file(first, home).blocked.is_empty(), "{first} / {home}");
    }
    // the units beside such a word count
    let p = read("G21 G90 M25 G08 P1\nG0 Z5\nG0 X10 Y10\nG1 Z-1 F300\nG1 X40 F1000\nG0 Z5\n");
    assert!((p.sections[0].min_z + 1.0 / 25.4).abs() < 1e-4);
}

#[test]
fn our_own_files_and_harmless_words_are_not_refused() {
    for d in gcarve_core::postdef::post_library().iter().filter(|d| d.plasma.is_empty() && d.linear.contains('G')) {
        let p = read(&post_jobs(&[job(18000)], d)[0].text);
        // (MultiCam counts Z downwards and feeds per second: read as ordinary G-code it would be cut in the air)
        assert_eq!(p.blocked.is_empty(), !d.id.starts_with("multicam"), "{}: {:?}", d.id, p.blocked);
    }
    for h in ["G17 G20 G40 G69 G80 G90 G98", "G20 G90\nG17 G64 P0.001 Q0.001", "G20 G54 G90\nG55", "G20 G90 G50\nG52 X0 Y0", "G20 G90\nG27", "G20 G90\nG08 P1", "G20 G90\nG61.1", "G20 G90\nG187 P2", "G20 G90\nG103 P1"] {
        let p = read(&format!("{h}\nG0 Z0.2\nG0 X1 Y1\nG1 Z-0.1 F20\nG1 X2 F30\nG0 Z0.2\nG91 G30 Z0\nG90\nG55 X0 Y0\nM99\n"));
        assert!(p.blocked.is_empty(), "{h}: {:?}", p.blocked);
    }
    let two = read("G20 G90 G54\nG0 Z0.2\nG0 X1 Y1\nG1 Z-0.1 F20\nG1 X2 F30\nG0 Z0.2\nG55\nG0 X1 Y1\nG1 Z-0.1\nG1 X2\nG0 Z0.2\n");
    assert!(!two.blocked.is_empty(), "two boards on one spot");
    let two = read("G20 G90\nG0 Z0.2\nG0 X1 Y1\nG1 Z-0.1 F20\nG1 X2 F30\nG0 Z0.2\nG55\nG0 X1 Y1\nG1 Z-0.1\nG1 X2\nG0 Z0.2\n");
    assert!(!two.blocked.is_empty(), "G54 is where a file cuts that names none");
    assert!(!read("G20 G90\nG0 Z0.2\nM99\nG0 X1 Y1\nG1 Z-0.1 F20\nG1 X2 F30\n").blocked.is_empty(), "a subprogram");
}

#[test]
fn place_holders_and_fast_moves_without_g0_are_said() {
    let base = |hdr: &str, rapid: &str| post_from_vectric_pp(&format!("POST_NAME = \"T\"\nUNITS = \"INCHES\"\n{VARS}begin HEADER\n\"{hdr}\"\n\"[S]M3\"\nbegin RAPID_MOVE\n\"{rapid}\"\nbegin FEED_MOVE\n\"G1[X][Y][Z][F]\"\nbegin FOOTER\n\"M5\"\n")).unwrap();
    assert!(style_faults(&base("G90", "G0[X][Y][Z]")).is_empty());
    assert!(style_faults(&base("G0 G54 G90 [X] [Y]", "G0[X][Y][Z]"))[0].contains("place-holders"));
    for r in ["[X][Y][Z]", "G1[X][Y][Z]"] {
        assert_eq!(style_faults(&base("G90", r)), ["it makes its fast moves at the cutting feed"], "{r}");
    }
}

#[test]
fn a_bits_size_is_read_in_its_own_unit() {
    let d = |unit: &str, tool: &str| read(&format!("{unit} G90\n({tool})\nT1 M6\nG0 X0 Y0 Z5\nG1 Z-0.1 F20\nG1 X2 F60\nG0 Z5\n")).sections[0].guess.diameter.unwrap();
    for (unit, tool, want) in [("G20", "T1 D=6mm flat end mill", 6.0 / 25.4), ("G21", "T1 D=0.25in flat end mill", 0.25), ("G21", "T1 D=1 CR=0 - ZMIN=-1 - flat end mill", 1.0 / 25.4), ("G20", "T1 D=2 CR=0 - ZMIN=-1 - flat end mill", 2.0), ("G21", "T1 D=6.35 CR=0 - ZMIN=-3 - flat end mill", 0.25), ("G21", "T1 D=1 mm flat end mill", 1.0 / 25.4), ("G21", "T1 D=1 flat end mill", 1.0 / 25.4), ("G20", "T1 D=2\" surfacing end mill", 2.0), ("G20", "T1 D=2 in end mill", 2.0), ("G21", "T1 kırıcı parmak freze çapı D=6 end mill", 6.0 / 25.4)] {
        assert!((d(unit, tool) - want).abs() < 1e-6, "{unit} {tool}: {}", d(unit, tool));
    }
}

// ---- what else was open from the first round ----

/// An air cut is over the board whatever the job's depth: one of an imported file 1.5 in deep still ran 0.44 in into it.
#[test]
fn an_air_cut_cuts_nothing_however_deep_the_job_is() {
    use gcarve_core::document::{Op, OpType, Shape, Side};
    let lowest = |d: &Document| {
        let gen = pipeline::regenerate(d);
        let raise = pipeline::air_cut_raise(d);
        let r = pipeline::export(d, &gen, "p", "t", raise, gcarve_core::postdef::find_post("grbl-in").unwrap());
        r.files.iter().flat_map(|f| parse_program(&f.text, 400.0).motions).filter(|m| !m.machine_coords && m.line > 1).map(|m| m.to.z).fold(9.0, f64::min)
    };
    let mut d = Document::default();
    d.material = Material { w: 12.0, h: 12.0, t: 0.75, auto_feeds: false, ..Default::default() };
    d.tools = vec![Tool { name: "Mill".into(), diameter: 0.25, stepdown: 1.0, feed_xy: 100.0, feed_z: 30.0, rpm: 16000, ..Default::default() }];
    d.shapes = vec![Shape { id: 1, c: gcarve_core::geom::make_rect(2.0, 2.0, 6.0, 6.0), ..Default::default() }];
    d.sync_sheet();
    let mut deep = d.clone();
    deep.ops = vec![Op { kind: OpType::Profile, name: "P".into(), side: Side::On, depth: 1.8, shape_ids: vec![1], ..Default::default() }];
    apply_import(&mut d, "G20 G90\nG0 Z0.2\nG0 X1 Y1\nG1 Z-1.5 F20\nG1 X4 F60\nG0 Z0.2\n", "p", &[Some(0)], false, false);
    // a model deeper than its board, Z zero on the table
    let mut model = d.clone();
    (model.ops, model.shapes) = (vec![Op { kind: OpType::Relief, name: "3D".into(), relief: 1, stepover: 0.4, ..Default::default() }], vec![]);
    model.reliefs = vec![gcarve_core::document::Relief { id: 1, x: 2.0, y: 2.0, w: 3.0, h: 3.0, depth: 1.5, nx: 30, ny: 30, height: (0..900).map(|k| if k % 30 < 15 { 1.0 } else { 0.0 }).collect(), ..Default::default() }];
    model.next_relief_id = 2;
    model.material.z_bottom = true;
    model.sync_sheet();
    assert!(lowest(&model) > 0.95, "{}", lowest(&model)); // (from the table: 0.75 is the board's top)
    for d in [&d, &deep] {
        assert!(lowest(d) > 0.2, "{}", lowest(d));
    }
}

/// our own styles, by the same measure
#[test]
fn every_built_in_style_writes_every_move_as_what_it_is() {
    for d in gcarve_core::postdef::post_library().iter().filter(|d| d.plasma.is_empty()) {
        let f = style_faults(d);
        assert!(f.is_empty(), "{}: {f:?}\n{}", d.id, post_jobs(&[job(18000)], d)[0].text);
    }
}

/// GCARVE_PP_DIR=<folder of .pp files>: how many of them come out wrong
#[test]
#[ignore]
fn pp_survey() {
    let mut n = std::collections::BTreeMap::<String, Vec<String>>::new();
    for e in std::fs::read_dir(std::env::var("GCARVE_PP_DIR").unwrap()).unwrap().flatten().filter(|e| e.path().extension().is_some_and(|x| x == "pp")) {
        let name = e.path().file_stem().unwrap().to_string_lossy().to_string();
        let text: String = std::fs::read(e.path()).unwrap().iter().map(|&b| b as char).collect();
        let f = match post_from_vectric_pp(&text) {
            Ok(d) => style_faults(&d).iter().map(|s| s.to_string()).collect(),
            Err(_) => vec!["refused".to_string()],
        };
        for k in if f.is_empty() { vec!["right".to_string()] } else { f } {
            n.entry(k).or_default().push(name.clone());
        }
    }
    for (k, mut v) in n {
        v.sort();
        println!("== {k}: {}\n   {}", v.len(), if k == "right" { String::new() } else { v.join(" | ") });
    }
}

/// A maker's header that fetches the first bit itself: the change block called it again (by hand: asked for twice).
#[test]
fn the_first_bit_is_called_once() {
    let code = |t: &str, c: char| t.lines().filter(|l| { let l = l.split('(').next().unwrap_or(""); l.split_whitespace().any(|w| w.starts_with(c) && matches!(w[1..].trim_start_matches('0').split(|c: char| !c.is_ascii_digit()).next(), Some("6"))) || l.contains("M6T") }).count();
    for d in gcarve_core::postdef::post_library().iter().filter(|d| !d.tool_change.is_empty() && d.plasma.is_empty()) {
        let one = &post_jobs(&[job(18000)], d)[0].text;
        assert!(code(one, 'M') <= 1, "{}\n{one}", d.id);
        let f = style_faults(d);
        assert!(f.is_empty(), "{}: {f:?}", d.id);
    }
    // the spindle still starts, and the length offset of a second bit too
    let hammer = gcarve_core::postdef::find_post("hammer-mm").unwrap();
    let mut two = [job(18000), job(12000)];
    (two[0].slot, two[1].slot, two[1].tool) = (1, 2, "Other".into());
    let t = &post_jobs(&two, hammer)[0].text;
    assert!(t.contains("M6T1") && t.contains("M6T2") && t.contains("G43H2") && t.matches("M6T").count() == 2, "{t}");
}

/// … but only when the header's bit is this job's, and never with a piece of the way out of the rack.
#[test]
fn a_header_that_fetches_another_bit_or_a_way_out_of_the_rack() {
    let style = |header: &str, change: &str| gcarve_core::postdef::PostDef { id: "user-x".into(), header: header.into(), tool_change: change.into(), footer: "M5\nM30\n".into(), ..gcarve_core::postdef::find_post("linuxcnc-in").cloned().unwrap_or_default() };
    let one = |d: &gcarve_core::postdef::PostDef| post_jobs(&[job(12000)], d)[0].text.clone();
    let t = one(&style("G20 G90\nM6 T2 ;ROUTER\nM3 S16000\n", "M5\nM06 T{TOOLNUM}\nM3 S{RPM}\n"));
    assert!(t.contains("M06 T1"), "{t}");
    let t = one(&style("G20 G90\nT{TOOLNUM} M06\nM3 S{RPM}\n", "M5\nG0 G53 X9 Y7\nT{TOOLNUM} M06\nG91 Y15.0\nG90\nG43 H{TOOLNUM}\n"));
    assert!(!t.contains("G91") && t.contains("G43 H1") && t.matches("M06").count() == 1, "{t}");
    // a pause looks like a move along X; a move may name the modes
    for keep in ["G04 X5.", "G0 G90 G55 X0 Y0"] {
        let t = one(&style("G20\nM6 T{TOOLNUM}\nM3 S{RPM}\n", &format!("M5\nM6 T{{TOOLNUM}}\nM3 S{{RPM}}\n{keep}\n")));
        assert!(t.contains(keep), "{t}");
    }
    let t = one(&style("G20\nM6 T{TOOLNUM}\nM3 S{RPM}\n", "M5\nG90 M6 T{TOOLNUM}\n"));
    assert!(t.contains("G90 M6 T1"), "{t}");
}

/// Two bits in the header (a laser beside the spindle), and short project names with a tool changer's one file.
#[test]
fn a_laser_beside_the_spindle_and_two_letter_projects() {
    let d = gcarve_core::postdef::PostDef { id: "user-x".into(), header: "G20\nT{TOOLNUM} M6\nG43 H{TOOLNUM}\nT90 M6\nG43 H90\n".into(), tool_change: "M5\nT{TOOLNUM} M6\nG43 H{TOOLNUM}\nM3 S{RPM}\n".into(), footer: "M5\nM30\n".into(), ..gcarve_core::postdef::find_post("linuxcnc-in").cloned().unwrap_or_default() };
    let t = post_jobs(&[job(12000)], &d)[0].text.clone();
    assert!(t[..t.find("G1").unwrap()].rfind("T1 M6") > t.find("T90 M6"), "{t}");
    let atc = gcarve_core::postdef::post_library().iter().find(|p| !p.tool_change.is_empty() && p.plasma.is_empty()).unwrap();
    for (name, want) in [("P1_01_End_Mill", "P1_01_End_Mill"), ("01_End_Mill", "End_Mill"), ("12_01_End_Mill", "12_01_End_Mill"), ("sign_01_V", "sign_01_V")] {
        let mut j = job(12000);
        j.filename = name.into();
        assert!(post_jobs(&[j], atc)[0].filename.starts_with(&format!("{want}.")), "{name}");
    }
}
