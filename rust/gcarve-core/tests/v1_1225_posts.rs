//! The hunt before 1.0 (2026-12-25): each test is a fault found then in the written G-code or the toolpaths.
use gcarve_core::document::{Document, Entry, Op, OpType, Tool, ToolType};
use gcarve_core::geom::make_rect;
use gcarve_core::job::MoveType;
use gcarve_core::pipeline::{self, Tiling};
use gcarve_core::postdef::{post_from_vectric_pp, PostDef};

fn post(id: &str) -> PostDef {
    gcarve_core::find_post(id).unwrap().clone()
}
fn bit(name: &str, d: f64, slot: i32, rpm: i32) -> Tool {
    Tool { name: name.into(), diameter: d, feed_xy: 100.0, feed_z: 30.0, rpm, stepdown: 0.25, slot, ..Default::default() }
}
fn doc(tools: Vec<Tool>) -> Document {
    let mut d = Document::default();
    (d.material.w, d.material.h, d.material.t) = (48.0, 24.0, 0.75);
    d.material.auto_feeds = false;
    d.sync_sheet();
    d.tools = tools;
    d
}
fn profile(d: &mut Document, name: &str, tool: i32, x: f64, depth: f64) {
    let id = d.add(make_rect(x, 2.0, x + 3.0, 5.0), None);
    d.ops.push(Op { kind: OpType::Profile, name: name.into(), tool, depth, shape_ids: vec![id], ..Default::default() });
}
fn files(d: &Document, p: &PostDef, raise: f64) -> Vec<(String, String)> {
    pipeline::export(d, &pipeline::regenerate(d), "job", "t", raise, p).files.into_iter().map(|f| (f.filename, f.text)).collect()
}
fn code(t: &str) -> Vec<String> {
    t.lines().map(|l| l.split(['(', '[', ';', '\'']).next().unwrap().trim().to_string()).filter(|l| !l.is_empty()).collect()
}
fn word(l: &str, c: char) -> Option<f64> {
    let i = l.find(c)?;
    let s: String = l[i + 1..].chars().take_while(|c| c.is_ascii_digit() || matches!(c, '.' | '-')).collect();
    s.parse().ok()
}

/// "Raise Z by" took any number above 0: 0.25 in on a cut through a 0.75 in board went half an inch into the wood
/// with the spindle on, in a file whose header says the bit stays above the board.
#[test]
fn an_air_cut_never_goes_into_the_board_however_small_the_typed_raise() {
    let mut d = doc(vec![bit("A", 0.25, 0, 18000)]);
    profile(&mut d, "P", 0, 2.0, 0.75);
    let (name, t) = files(&d, &post("grbl-in"), 0.25).remove(0);
    assert!(name.contains("AIRCUT"), "{name}");
    let low = code(&t).iter().filter_map(|l| word(l, 'Z')).fold(f64::MAX, f64::min);
    assert!(low > 0.0, "lowest Z {low}\n{t}");
    // a bigger raise than needed is kept as typed
    let high = files(&d, &post("grbl-in"), 3.0).remove(0).1;
    assert!((code(&high).iter().filter(|l| l.starts_with("G1")).filter_map(|l| word(l, 'Z')).fold(f64::MAX, f64::min) - 2.25).abs() < 1e-6, "{high}");
}

/// Ramp entry ramped only the first ring of a pass: the second shape (and every ring past an island) was entered
/// straight down to the pass depth.
#[test]
fn a_ramped_pocket_ramps_into_every_shape() {
    let mut d = doc(vec![bit("A", 0.25, 0, 18000)]);
    let a = d.add(make_rect(2.0, 2.0, 5.0, 5.0), None);
    let b = d.add(make_rect(20.0, 2.0, 23.0, 5.0), None);
    d.ops.push(Op { kind: OpType::Pocket, name: "Pk".into(), tool: 0, depth: 0.2, entry: Entry::Ramp, ramp_length: 1.0, shape_ids: vec![a, b], ..Default::default() });
    let g = pipeline::regenerate(&d);
    let (mut x, mut y, mut z, mut straight_down) = (0.0, 0.0, 1.0, 0);
    for m in g.paths.iter().flatten().flat_map(|t| &t.moves) {
        let (nx, ny, nz) = (m.x.unwrap_or(x), m.y.unwrap_or(y), m.z.unwrap_or(z));
        if m.kind == MoveType::Linear && nz < z - 1e-9 && nz < -1e-6 && (nx - x).hypot(ny - y) < 1e-9 {
            straight_down += 1;
        }
        (x, y, z) = (nx, ny, nz);
    }
    assert_eq!(straight_down, 0, "moves straight down into the wood");
}

/// A tile (and a merged file) starts with one rapid to X, Y and the lift height together. Where the header lifts
/// nothing, that is a slanted move from wherever the bit was touched off (the fault of inbox #264, in tiles).
#[test]
fn a_tiled_file_lifts_before_it_goes_sideways() {
    let mut d = doc(vec![bit("A", 0.25, 0, 18000)]);
    profile(&mut d, "P", 0, 2.0, 0.2);
    profile(&mut d, "Q", 0, 30.0, 0.2);
    for id in ["grbl-in", "mach3-in", "estlcam-mm"] {
        let r = pipeline::export_tiled(&d, &pipeline::regenerate(&d), "job", "t", 0.0, &post(id), Some(Tiling { along_x: true, len: 24.0, overlap: 0.0 }));
        assert!(r.files.len() >= 2, "{id}: {} files", r.files.len());
        for f in &r.files {
            let c = code(&f.text);
            let first = c.iter().find(|l| l.starts_with("G0") || l.starts_with("G00")).unwrap();
            assert!(first.contains('Z') && !first.contains('X') && !first.contains('Y'), "{id} {}: first move {first:?}", f.filename);
        }
    }
}

const SHOPBOT_PP: &str = "POST_NAME = \"sb\"\nFILE_EXTENSION = \"sbp\"\nUNITS = \"inches\"\nvar SPINDLE_SPEED = [S|A||1.0]\nvar CUT_RATE    = [FC|A||1.1|0.0166]\nvar PLUNGE_RATE = [FP|A||1.1|0.0166]\nvar X_POSITION = [X|A||1.6]\nvar Y_POSITION = [Y|A||1.6]\nvar Z_POSITION = [Z|A||1.6]\nvar Z_HOME_POSITION = [ZH|A||1.6]\nbegin HEADER\n\"'Set router RPM to [S]\"\n\"SO,1,1\"\n\"PAUSE,2\"\n\"MS,[FC],[FP]\"\n\"JZ,[ZH]\"\nbegin RAPID_MOVE\n\"J3,[X],[Y],[Z]\"\nbegin FIRST_FEED_MOVE\n\"M3,[X],[Y],[Z]\"\nbegin FEED_MOVE\n\"M3,[X],[Y],[Z]\"\nbegin NEW_SEGMENT\n\"MS,[FC],[FP]\"\nbegin FOOTER\n\"JZ,[ZH]\"\n\"SO,1,0\"\n";

/// ShopBot's cutting move is "M3,x,y,z": read as spindle-on M3, it was taken out of every 0 RPM file (drag knife,
/// ghost run), which then held jogs only. Vectric's own ShopBot posts wrote "MS,," (no speed set at all) and their
/// router-on line "SO,1,1" was not known as one.
#[test]
fn shopbot_files_keep_their_moves_and_set_their_speed() {
    let cuts = |t: &str| code(t).iter().filter(|l| l.starts_with("M3,")).count();
    for rpm in [18000, 0] {
        let mut d = doc(vec![bit("A", 0.25, 0, rpm)]);
        profile(&mut d, "P", 0, 2.0, 0.2);
        let t = files(&d, &post("shopbot-in"), 0.0).remove(0).1;
        assert!(cuts(&t) >= 4, "rpm {rpm}: {t}");
        assert_eq!(code(&t).iter().any(|l| l == "C6"), rpm > 0, "rpm {rpm}: {t}");
        let pp = post_from_vectric_pp(SHOPBOT_PP).unwrap();
        let t = files(&d, &pp, 0.0).remove(0).1;
        let c = code(&t);
        assert!(cuts(&t) >= 4, "rpm {rpm}: {t}");
        assert_eq!(c.iter().any(|l| l == "SO,1,1"), rpm > 0, "rpm {rpm}: {t}");
        assert!(c.iter().any(|l| l == "SO,1,0"), "{t}");
        // 100 and 30 in/min in inches a second
        let ms: Vec<&String> = c.iter().filter(|l| l.starts_with("MS,")).collect();
        assert!(ms.len() >= 2 && ms.iter().all(|l| *l == "MS,1.7,0.5"), "{ms:?}\n{t}");
    }
}

/// A drag knife (0 RPM) beside a spinning bit in one tool-change file got "M3 S0": a router on a relay runs on any M3.
#[test]
fn a_drag_knife_in_a_tool_change_file_never_starts_the_spindle() {
    let mut d = doc(vec![bit("Knife", 0.05, 1, 0), bit("B", 0.25, 2, 18000)]);
    profile(&mut d, "K", 0, 2.0, 0.02);
    profile(&mut d, "P", 1, 10.0, 0.2);
    profile(&mut d, "K2", 0, 20.0, 0.02);
    for id in ["grbl-m6-in", "mach3-atc-in", "linuxcnc-atc-in"] {
        let Some(p) = gcarve_core::find_post(id) else { continue };
        let fs = files(&d, p, 0.0);
        assert_eq!(fs.len(), 1, "{id}");
        let c = code(&fs[0].1);
        let has = |l: &str, ws: &[&str]| l.split_whitespace().any(|w| ws.contains(&w));
        let on: Vec<&String> = c.iter().filter(|l| has(l, &["M3", "M03"])).collect();
        assert!(!on.is_empty() && on.iter().all(|l| l.contains("S18000")), "{id}: {on:?}\n{}", fs[0].1);
        // and the spindle is on for no cut of the knife: between a knife's T line and the next T line, no spindle-on
        let (mut knife, mut spinning) = (false, false);
        for l in &c {
            if has(l, &["M6", "M06"]) {
                knife = has(l, &["T1"]);
            }
            if has(l, &["M5", "M05"]) {
                spinning = false;
            }
            if has(l, &["M3", "M03"]) {
                spinning = true;
            }
            assert!(!(knife && spinning && l.starts_with("G1")), "{id}: the knife cuts with the spindle on at {l:?}\n{}", fs[0].1);
        }
    }
}

/// {TOOLNUM} in a file's header was the bit's slot or 1, not the number the bit has everywhere else: a bit without a
/// slot was announced as T1, the number of the bit in slot 1.
#[test]
fn the_header_names_the_bit_by_its_own_number() {
    let mut d = doc(vec![bit("A", 0.25, 0, 18000), bit("B", 0.125, 1, 18000)]);
    profile(&mut d, "PA", 0, 2.0, 0.2);
    profile(&mut d, "PB", 1, 10.0, 0.2);
    let mut p = post("grbl-in");
    p.header = format!("T{{TOOLNUM}} M6\n{}", p.header);
    let fs = files(&d, &p, 0.0);
    assert_eq!(fs.len(), 2);
    let t_of = |t: &str| code(t).iter().find(|l| l.contains("M6")).cloned().unwrap();
    assert_eq!(t_of(&fs[0].1), "T2 M6", "{}", fs[0].1);
    assert_eq!(t_of(&fs[1].1), "T1 M6", "{}", fs[1].1);
}

/// A bit of diameter 0 (a project or Fusion tool file from elsewhere) made the raster pocket's row loop run until
/// memory was gone; a V-bit of angle 0 gave a countersink 250,000 in deep; a peck of nothing gave pecks without end.
#[test]
fn a_bit_without_a_width_or_an_angle_is_refused_not_cut_with() {
    let mut d = doc(vec![Tool { diameter: 0.0, ..bit("Zero", 0.0, 0, 18000) }, Tool { kind: ToolType::VBit, angle: 0.0, ..bit("V0", 0.5, 0, 18000) }, bit("Drill", 0.25, 0, 18000)]);
    let a = d.add(make_rect(2.0, 2.0, 5.0, 5.0), None);
    let h = d.add(gcarve_core::geom::make_ellipse(10.0, 10.0, 0.125, 0.125), None);
    d.ops.push(Op { kind: OpType::Pocket, name: "Raster".into(), tool: 0, depth: 0.2, raster: true, shape_ids: vec![a], ..Default::default() });
    d.ops.push(Op { kind: OpType::Pocket, name: "Rings".into(), tool: 0, depth: 0.2, shape_ids: vec![a], ..Default::default() });
    d.ops.push(Op { kind: OpType::Drill, name: "Sink".into(), tool: 1, depth: 0.1, countersink: 0.5, shape_ids: vec![h], ..Default::default() });
    d.ops.push(Op { kind: OpType::Drill, name: "Peck".into(), tool: 2, depth: 0.5, peck: 1e-9, shape_ids: vec![h], ..Default::default() });
    let g = pipeline::regenerate(&d);
    for i in 0..3 {
        assert!(g.paths[i].iter().all(|t| t.moves.is_empty()), "{} still cuts", d.ops[i].name);
    }
    assert!(g.warnings.iter().any(|w| w.contains("no diameter")) && g.warnings.iter().any(|w| w.contains("V-bit")), "{:?}", g.warnings);
    let pecks = g.paths[3].iter().flat_map(|t| &t.moves).count();
    assert!(pecks > 2 && pecks < 5000, "{pecks} moves");
}
