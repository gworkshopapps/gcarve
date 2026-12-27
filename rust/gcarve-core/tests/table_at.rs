//! "On the table at" (Material::table_at, ticket #415): a board at a fixed spot of the machine's table. Every X / Y of every
//! post moves by exactly that much, nothing else changes, and at 0, 0 nothing changes at all.
use gcarve_core::document::{Document, MachineLimits, ToolType};
use gcarve_core::pipeline::{self, Tiling};
use gcarve_core::postdef::{post_library, PostDef};
use gcarve_core::project::{load_project, save_project};
use std::path::PathBuf;

const AT: [f64; 2] = [10.0, 75.0]; // whole numbers in inches and in mm: no last-digit rounding between the two files

fn showcase(at: [f64; 2]) -> Document {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut doc = load_project(&std::fs::read_to_string(root.join("samples/showcase.tlp")).unwrap()).unwrap();
    for i in (0..doc.sheets.len() as i32).rev() {
        doc.set_active_sheet(i);
        doc.material.table_at = at;
        doc.sync_sheet();
    }
    doc
}
fn export(doc: &Document, post: &PostDef, raise: f64, tiling: Option<Tiling>, ghost: bool) -> pipeline::ExportResult {
    pipeline::export_tiled_with(doc, &pipeline::regenerate(doc), "p", "t", raise, post, tiling, ghost)
}
/// a line as (the letter or sign before, number) and the text around the numbers
fn words(l: &str) -> (String, Vec<(char, f64)>) {
    let b: Vec<char> = l.chars().collect();
    let (mut text, mut out, mut i) = (String::new(), Vec::new(), 0);
    while i < b.len() {
        let digit = |k: usize| b.get(k).is_some_and(|c| c.is_ascii_digit());
        if digit(i) || (matches!(b[i], '-' | '.') && (digit(i + 1) || b.get(i + 1) == Some(&'.') && digit(i + 2))) {
            let from = i;
            i += 1;
            while i < b.len() && (b[i].is_ascii_digit() || b[i] == '.') { i += 1; }
            if let Ok(v) = b[from..i].iter().collect::<String>().parse() {
                let before = b[..from].iter().rev().find(|c| **c != ' ').copied().unwrap_or(' ');
                out.push((before.to_ascii_uppercase(), v));
                text.push('#');
                continue;
            }
            text.extend(&b[from..i]);
        } else {
            text.push(b[i]);
            i += 1;
        }
    }
    (text, out)
}
/// every number of `moved` against `plain`; how many X / Y words moved
fn compare(who: &str, post: &PostDef, plain: &str, moved: &str, at: [f64; 2]) -> usize {
    let note = |l: &&str| !l.contains("ZERO IS ON THE TABLE");
    let lines: Vec<&str> = moved.lines().filter(note).collect();
    let notes = moved.lines().count() - lines.len();
    assert!(notes == 1 || notes == 0 && post.comment.is_empty(), "{who}: the header says once where zero is (a style without comments can't)");
    assert_eq!(plain.lines().count(), lines.len(), "{who}: the same lines");
    let unit = if post.inches { 1.0 } else { 25.4 };
    let by = [0, 1].map(|k| at[k] * unit * post.axis_scale[k]);
    let mut n = 0;
    // (numbered lines: the note is one more)
    let bare = |l: &'_ str| -> String { let t = l.trim_start_matches('N'); if t.starts_with(|c: char| c.is_ascii_digit()) { t.trim_start_matches(|c: char| c.is_ascii_digit()).to_string() } else { l.to_string() } };
    for (a, b) in plain.lines().zip(lines) {
        let (a, b) = (&*bare(a), &*bare(b));
        if a.trim().starts_with(['(', '[', ';', '\'', '%', '/']) {
            assert_eq!(a, b, "{who}: a comment changed");
            continue;
        }
        let ((ta, wa), (tb, wb)) = (words(a), words(b));
        assert!(ta == tb && wa.len() == wb.len(), "{who}: {a} / {b}");
        for ((l, p), (_, q)) in wa.iter().zip(&wb) {
            let d = q - p;
            let is = |want: f64| (d - want).abs() < 1.1 * 10f64.powi(-post.decimals);
            // (a style's own home lines, {XH} {YH}, are the machine's zero)
            let home = |t: &&str| t.replace("{XH}", "0").replace("{YH}", "0").trim().ends_with(a.trim());
            let fixed = a.contains("G53") || a.contains("G28") || [&post.header, &post.footer, &post.tool_change].iter().any(|t| t.lines().any(|t| home(&t)));
            let words = post.linear.contains("{X}");
            let ok = match l {
                _ if !words => is(0.0) || is(by[0]) || is(by[1]), // plain numbers in a row (ShopBot, Roland)
                'X' if fixed => is(0.0),
                'Y' if fixed => is(0.0),
                'X' => is(by[0]),
                'Y' => is(by[1]),
                'Z' | 'I' | 'J' | 'K' | 'F' | 'S' | 'G' | 'M' | 'T' | 'N' => is(0.0),
                _ => is(0.0),
            };
            assert!(ok, "{who}: {l}{p} became {l}{q}\n{a}\n{b}");
            n += (!is(0.0)) as usize;
        }
    }
    n
}

#[test]
fn every_post_moves_x_and_y_by_exactly_the_boards_spot() {
    let (plain, mut moved) = (showcase([0.0; 2]), showcase(AT));
    assert_eq!(load_project(&save_project(&moved)).unwrap().sheets[1].table_at, AT, "saved with the project");
    assert!(!save_project(&plain).contains("tableAt"));
    for post in post_library().iter().filter(|p| p.plasma.is_empty()) {
        let (a, b) = (export(&plain, post, 0.0, None, false), export(&moved, post, 0.0, None, false));
        assert_eq!((a.files.len(), &a.safety, &a.plan), (b.files.len(), &b.safety, &b.plan), "{}", post.id);
        for (f, g) in a.files.iter().zip(&b.files) {
            assert_eq!(f.filename, g.filename);
            assert!(compare(&format!("{} {}", post.id, f.filename), post, &f.text, &g.text, AT) > 0, "{} {}: it moved", post.id, f.filename);
        }
        // not a letter of it, 0 / 0 again
        for m in moved.sheets.iter_mut() { m.table_at = [0.0; 2]; }
        moved.material.table_at = [0.0; 2];
        assert!(export(&moved, post, 0.0, None, false).files.iter().zip(&a.files).all(|(x, y)| x.text == y.text));
        for m in moved.sheets.iter_mut() { m.table_at = AT; }
        moved.material.table_at = AT;
    }
}

#[test]
fn the_air_cut_the_ghost_run_and_tiles_move_too_and_the_park_position_does_not() {
    let (mut plain, mut moved) = (showcase([0.0; 2]), showcase(AT));
    for id in ["mach3-mm", "mach3-nohome-in", "grbl-in"] {
        let post = gcarve_core::find_post(id).unwrap();
        let tile = Some(Tiling { along_x: true, len: plain.material.w * 0.6, overlap: 0.5 });
        for (raise, tiling, ghost) in [(1.0, None, false), (1.0, None, true), (0.0, tile, false)] {
            let (a, b) = (export(&plain, post, raise, tiling, ghost), export(&moved, post, raise, tiling, ghost));
            assert!(!a.files.is_empty() && a.files.len() == b.files.len());
            for (f, g) in a.files.iter().zip(&b.files) {
                assert!(compare(&g.filename, post, &f.text, &g.text, AT) > 0);
            }
        }
    }
    // the park position counts from the machine's zero already
    for d in [&mut plain, &mut moved] {
        d.material.home = Some([3.0, 4.0]);
        d.sync_sheet();
        let post = gcarve_core::find_post("grbl-in").unwrap();
        let r = export(d, post, 0.0, None, false);
        assert!(r.files[0].text.contains("G0 X3.0000 Y4.0000"), "{}", r.files[0].text);
    }
}

#[test]
fn plasma_a_rotary_job_and_the_travel_check() {
    let torch = |at| {
        let mut d = showcase(at);
        for t in &mut d.tools { t.kind = ToolType::Plasma; t.diameter = 0.06; }
        d
    };
    let (plain, moved) = (torch([0.0; 2]), torch(AT));
    for post in post_library().iter().filter(|p| !p.plasma.is_empty()) {
        let (a, b) = (export(&plain, post, 0.0, None, false), export(&moved, post, 0.0, None, false));
        let n: usize = a.files.iter().zip(&b.files).map(|(f, g)| compare(&format!("{} {}", post.id, f.filename), post, &f.text, &g.text, AT)).sum();
        assert!(n > 20, "{}", post.id);
    }
    // a blank turning on its axis has no spot on the table
    let mut d = showcase(AT);
    d.material.rotary = Some(3.0);
    d.sync_sheet();
    let post = gcarve_core::find_post("grbl-in").unwrap();
    assert!(!export(&d, post, 0.0, None, false).files.iter().filter(|f| f.filename.contains("Sheet1")).any(|f| f.text.contains("ON THE TABLE")));
    // the machine must reach the board's far side, not only be as big as the board
    let mut d = showcase([0.0; 2]);
    let (w, h) = (d.material.w, d.material.h);
    d.material.machine = Some(MachineLimits { name: "M".into(), travel_x: w + 10.0, travel_y: h + 10.0, ..Default::default() });
    let mut says = |at: [f64; 2], origin: i32| {
        (d.material.table_at, d.material.origin) = (at, origin);
        pipeline::machine_issues(&d, &[]).iter().any(|s| s.contains("on the table needs"))
    };
    assert!(!says([0.0, 0.0], 0) && !says([10.0, 10.0], 0) && says([10.1, 0.0], 0) && says([0.0, 10.95], 0));
    // zero at the top right, the board to its left and below; and one the zero lies inside of
    assert!(!says([-10.0, -10.0], 3) && says([-10.1, 0.0], 3) && !says([-5.0, -5.0], 0));
}

#[test]
fn our_own_file_comes_back_to_the_same_place_and_the_setup_sheet_says_where_zero_is() {
    let doc = showcase(AT);
    let gen = pipeline::regenerate(&doc);
    let post = gcarve_core::find_post("grbl-in").unwrap();
    let f = &export(&doc, post, 0.0, None, false).files[0];
    let low = |d: &Document| {
        let p = gcarve_core::gimport::read_program(&f.text, "p", &d.material);
        p.sections.iter().flat_map(|s| gcarve_core::gimport::section_toolpaths(&s.gcode, "p")).flat_map(|t| t.moves).filter_map(|m| m.x).fold(f64::MAX, f64::min)
    };
    let (here, elsewhere) = (low(&doc), low(&showcase([0.0; 2])));
    assert!(here < 2.0 && (elsewhere - here - AT[0]).abs() < 1e-3, "{here} {elsewhere}");
    let sheet = |d: &Document| pipeline::setup_sheet(d, &gen, "p", "d", 0.0, post, &[], &mut |_, _| None);
    assert!(sheet(&doc).contains("X 10.000 in, Y 75.000 in") && !sheet(&showcase([0.0; 2])).contains("On the table"));
}
