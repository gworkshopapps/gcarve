//! The hunt before 1.0 (2026-12-25): each test is a way to lose work, or to send a machine something wrong, found then.
use super::*;
use gcarve_core::document::{Op, OpType};
use gcarve_core::geom::make_rect;

type H = egui_kittest::Harness<'static, App>;

fn app() -> H {
    crate::ui_e2e::sandbox();
    let mut h: H = egui_kittest::Harness::builder().with_size(egui::vec2(1400.0, 900.0)).with_max_steps(400).build_eframe(|cc| App::new(cc));
    h.run_steps(4);
    h
}
fn project(n: usize) -> Vec<u8> {
    let mut d = gcarve_core::document::Document::default();
    for k in 0..n {
        d.add(make_rect(k as f64 * 3.0, 1.0, k as f64 * 3.0 + 2.0, 3.0), None);
    }
    files::project_file(&d)
}

/// File › Import adds to the open drawing. A project picked there (the file box's "All files", an assistant's
/// open_file) took the drawing's place instead: unsaved work gone, no question, no undo.
#[test]
fn importing_a_project_leaves_the_open_drawing_alone() {
    let mut h = app();
    let id = h.state_mut().canvas.doc.add(make_rect(1.0, 1.0, 9.0, 9.0), None);
    h.state_mut().canvas.mutated();
    h.state_mut().files.test_picked(files::Picked { name: "other.tlp".into(), bytes: project(3), path: None, import: true });
    h.run_steps(4);
    let a = h.state();
    assert_eq!(a.canvas.doc.shapes.iter().map(|s| s.id).collect::<Vec<_>>(), [id], "{}", a.message);
    assert!(a.canvas.dirty && a.message.contains("File › Open"), "{}", a.message);
}

/// An empty drawing that is a saved file (a board and machine set up, nothing drawn yet) counted as a free tab: the
/// next project opened into it without a path of its own kept that file's path, and Save wrote over the file.
#[test]
fn a_saved_empty_drawing_is_not_opened_over() {
    let mut h = app();
    let mine = std::path::PathBuf::from("/nowhere/board-setup.tlp");
    h.state_mut().project_path = Some(mine.clone());
    h.state_mut().files.test_picked(files::Picked { name: "other.tlp".into(), bytes: project(2), path: None, import: false });
    h.run_steps(4);
    let a = h.state();
    assert_eq!(a.canvas.doc.shapes.len(), 2, "{}", a.message);
    assert_ne!(a.project_path.as_ref(), Some(&mine), "the opened drawing has the other file's path");
    // an account project the same
    let mut h = app();
    h.state_mut().cloud_id = "abc".into();
    h.state_mut().files.test_picked(files::Picked { name: "other.svg".into(), bytes: b"<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"2in\" height=\"2in\"><rect width=\"96\" height=\"96\"/></svg>".to_vec(), path: None, import: false });
    h.run_steps(4);
    assert!(h.state().cloud_id.is_empty() && !h.state().canvas.doc.shapes.is_empty(), "{}", h.state().message);
}

/// Send to GCarve Control used the plain GRBL style's header: the spindle started, waited two seconds and stopped
/// again before the first "put in the bit" question.
#[test]
fn nothing_spins_before_control_asks_for_the_first_bit() {
    let mut d = gcarve_core::document::Document::default();
    (d.material.w, d.material.h, d.material.t) = (24.0, 24.0, 0.75);
    d.sync_sheet();
    d.tools = vec![gcarve_core::document::Tool { name: "A".into(), diameter: 0.25, feed_xy: 100.0, feed_z: 30.0, rpm: 18000, stepdown: 0.25, ..Default::default() }];
    let id = d.add(make_rect(2.0, 2.0, 5.0, 5.0), None);
    d.ops.push(Op { kind: OpType::Profile, name: "P".into(), tool: 0, depth: 0.2, shape_ids: vec![id], ..Default::default() });
    let gen = gcarve_core::pipeline::regenerate(&d);
    let r = crate::control::prepare(&d, Some(&gen), "job").unwrap();
    assert_eq!(r.files.len(), 1);
    let lines: Vec<&str> = r.files[0].text.lines().collect();
    let m6 = lines.iter().position(|l| l.contains("M6")).expect("a bit question");
    assert!(lines[..m6].iter().all(|l| !l.starts_with("M3") && !l.starts_with("G4")), "{}", r.files[0].text);
    assert!(lines[m6..].iter().any(|l| l.starts_with("M3 S18000")) && lines.last() == Some(&"M30"), "{}", r.files[0].text);
}

/// Six guide topics (work offset, rotary, park, merge, turning, rounding) had a "Do it" that only said
/// "job: not available yet in this build".
#[test]
fn every_do_it_of_the_guide_is_a_command_the_app_knows() {
    let mut cmds: Vec<&str> = crate::dialogs::guide::TOPICS.iter().map(|t| t.2).filter(|c| !c.is_empty() && !matches!(*c, "quit" | "closetab" | "mcp")).collect();
    cmds.sort();
    cmds.dedup();
    assert!(cmds.len() > 30 && cmds.contains(&"job"), "{cmds:?}");
    let mut unknown = Vec::new();
    for chunk in cmds.chunks(12) {
        let mut h = app();
        for c in chunk {
            h.state_mut().message.clear();
            h.state_mut().test_push(c);
            h.run_steps(3);
            if h.state().message.contains("not available yet") {
                unknown.push(*c);
            }
        }
    }
    assert!(unknown.is_empty(), "{unknown:?}");
}
