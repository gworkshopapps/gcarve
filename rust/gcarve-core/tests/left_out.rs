//! Ticket #415: toolpaths switched off in the list were still in the G-code (the simulation left them out).
use gcarve_core::document::{Document, Op, OpType, Tool};
use gcarve_core::geom::make_rect;
use gcarve_core::pipeline::{self, Pick};

/// four toolpaths, two bits: Corner + Trough with A, Lettering + Gingerbread with B; two sheets, all on both
fn doc() -> Document {
    let mut d = Document::default();
    (d.material.w, d.material.h, d.material.t) = (24.0, 24.0, 0.75);
    d.sync_sheet();
    d.sheets.push(d.sheets[0].clone());
    let bit = |name: &str, diameter: f64| Tool { name: name.into(), diameter, feed_xy: 100.0, feed_z: 30.0, rpm: 18000, stepdown: 0.25, ..Default::default() };
    d.tools = vec![bit("A", 0.25), bit("B", 0.125)];
    for (i, (name, tool)) in [("Corner", 0), ("Trough", 0), ("Lettering", 1), ("Gingerbread", 1)].into_iter().enumerate() {
        let mut ids = Vec::new();
        for sheet in 0..2 {
            let id = d.add(make_rect(1.0 + 5.0 * i as f64, 2.0, 4.0 + 5.0 * i as f64, 5.0), None);
            d.find_mut(id).unwrap().sheet = sheet;
            ids.push(id);
        }
        d.ops.push(Op { kind: OpType::Profile, name: name.into(), tool, depth: 0.2, shape_ids: ids, ..Default::default() });
    }
    d
}
const NAMES: [&str; 4] = ["Corner", "Trough", "Lettering", "Gingerbread"];

/// the XY words of a file, comments cut off: where it really goes
fn cuts(text: &str) -> Vec<String> {
    text.lines().map(|l| l.split(['[', '(', ';']).next().unwrap().trim()).filter(|l| l.contains('X') || l.contains('Y')).map(String::from).collect()
}

#[test]
fn a_toolpath_switched_off_is_in_no_file_of_any_post_and_is_named() {
    for post in gcarve_core::postdef::post_library().iter().filter(|p| p.plasma.is_empty()) {
        for on in 0..16u32 {
            if !matches!(on, 0 | 1 | 4 | 6 | 15) {
                continue;
            }
            let mut d = doc();
            for (i, o) in d.ops.iter_mut().enumerate() {
                o.visible = on >> i & 1 == 1;
            }
            // the same drawing without them = what must come out
            let mut bare = d.clone();
            bare.ops.retain(|o| o.visible);
            for ghost in [false, true] {
                for raise in [0.0, 1.0] {
                    let run = |d: &Document| pipeline::export_tiled_with(d, &pipeline::regenerate(d), "p", "t", raise, post, None, ghost);
                    let (r, want) = (run(&d), run(&bare));
                    assert!(r.files.iter().map(|f| (&f.filename, &f.text)).eq(want.files.iter().map(|f| (&f.filename, &f.text))), "{} {on:04b}", post.id);
                    assert_eq!(r.plan, want.plan);
                    assert_eq!(r.safety, want.safety);
                    let off: Vec<&str> = NAMES.iter().enumerate().filter(|(i, _)| on >> i & 1 == 0).map(|(_, n)| *n).collect();
                    assert_eq!(r.left_out, off);
                    assert!(want.left_out.is_empty());
                }
            }
            let sheet = |d: &Document| pipeline::setup_sheet(d, &pipeline::regenerate(d), "p", "d", 0.0, post, &[], &mut |_, _| None);
            assert_eq!(sheet(&d), sheet(&bare), "{} {on:04b}: the setup sheet is about the same files", post.id);
        }
    }
}

#[test]
fn one_file_per_toolpath_whatever_the_post_and_the_merge_box_say() {
    for merge in [false, true] {
        let mut d = doc();
        d.sheets.iter_mut().for_each(|m| m.merge = merge);
        d.material.merge = merge;
        let gen = pipeline::regenerate(&d);
        for post in gcarve_core::postdef::post_library().iter().filter(|p| p.plasma.is_empty()) {
            let all = Pick { each: true, ..Default::default() };
            let r = pipeline::export_picked(&d, &gen, "p", "t", 0.0, post, None, false, &all);
            assert_eq!(r.files.len(), 8, "{}: four toolpaths on two sheets", post.id);
            for (k, f) in r.files.iter().enumerate() {
                assert!(r.plan[k].1.starts_with(NAMES[k % 4]) && !r.plan[k].1.contains(','), "{}: {:?}", post.id, r.plan[k]);
                assert!(f.filename.contains(NAMES[k % 4]), "{}: {}", post.id, f.filename);
                assert!(r.files[..k].iter().all(|o| o.filename != f.filename), "{}: two files called {}", post.id, f.filename);
            }
            // each file goes where the same toolpath exported alone goes, and nowhere else
            for (i, name) in NAMES.iter().enumerate() {
                let one = Pick { keep: (0..4).map(|k| k == i).collect(), ..Default::default() };
                let alone = pipeline::export_picked(&d, &gen, "p", "t", 0.0, post, None, false, &one);
                assert_eq!(cuts(&alone.files[0].text), cuts(&r.files[i].text), "{}: {name}", post.id);
            }
        }
    }
}

/// A rest pass is worked out against the toolpaths before it, in these files or not: leaving the first one out must
/// not turn the second into a full pass (on the sheet that is not open the toolpaths are worked out in the export).
#[test]
fn leaving_the_first_toolpath_out_does_not_change_the_others() {
    let d = doc();
    let gen = pipeline::regenerate(&d);
    let post = gcarve_core::find_post("grbl-in").unwrap();
    let pick = |keep: [bool; 4]| pipeline::export_picked(&d, &gen, "p", "t", 0.0, post, None, false, &Pick { keep: keep.to_vec(), each: true, ..Default::default() });
    let (all, some) = (pick([true; 4]), pick([false, true, false, true]));
    assert_eq!(some.files.len(), 4);
    for (a, b) in [(1, 0), (3, 1), (5, 2), (7, 3)] {
        assert_eq!(cuts(&all.files[a].text), cuts(&some.files[b].text));
    }
}
