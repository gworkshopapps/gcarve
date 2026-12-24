//! Code review 2026-12-23: each test is a fault found then in the app.
use super::*;
use gcarve_core::document::{Op, OpType, Picture, Tool as Bit};
use gcarve_core::geom::{make_rect, pt, Affine};

type H = egui_kittest::Harness<'static, App>;

fn app() -> H {
    crate::ui_e2e::sandbox();
    let mut h: H = egui_kittest::Harness::builder().with_size(egui::vec2(1400.0, 900.0)).with_max_steps(400).build_eframe(|cc| App::new(cc));
    h.run_steps(4);
    h
}
fn rect(c: &mut Canvas, x: f64) -> i32 {
    let id = c.doc.add(make_rect(x, 1.0, x + 2.0, 3.0), None);
    c.mutated();
    id
}
fn pick(c: &mut Canvas, ids: &[i32]) {
    c.sel = ids.iter().copied().collect();
    c.sel_changed();
}
fn profile(ids: &[i32]) -> Op {
    Op { kind: OpType::Profile, name: "P".into(), tool: 0, depth: 0.2, shape_ids: ids.to_vec(), ..Default::default() }
}

#[test]
fn deleting_a_vector_or_a_layer_keeps_toolpaths_that_name_none() {
    let mut c = Canvas::default();
    c.doc.ops.push(Op { kind: OpType::Relief, relief: 1, ..Default::default() });
    c.doc.ops.push(Op { kind: OpType::Imported, gcode: "G0 X0 Y0 Z1\n".into(), ..Default::default() });
    let id = rect(&mut c, 1.0);
    c.doc.ops.push(profile(&[id]));
    pick(&mut c, &[id]);
    c.delete_selected();
    assert_eq!(c.doc.ops.iter().map(|o| o.kind).collect::<Vec<_>>(), [OpType::Relief, OpType::Imported]);
    let mut l = c.doc.layers[0].clone();
    l.name = "Two".into();
    c.doc.layers.push(l);
    let id = c.doc.add(make_rect(5.0, 1.0, 6.0, 2.0), Some(1));
    c.doc.ops.push(profile(&[id]));
    c.remove_layer_with_vectors(1);
    assert_eq!(c.doc.ops.len(), 2);
}

#[test]
fn a_copied_toolpath_cuts_the_copy_and_only_the_copy() {
    for scope in 0..4 {
        let mut c = Canvas::default();
        let id = rect(&mut c, 1.0);
        c.doc.find_mut(id).unwrap().group = 1;
        let mut op = profile(&[id]);
        match scope {
            0 => op.group_scope = 1,
            1 => op.layer_scope = 0,
            2 => op.all_vectors = true,
            _ => op.tab_points = vec![[2.0, 1.0]],
        }
        c.doc.ops.push(op);
        pick(&mut c, &[id]);
        c.duplicate();
        let copy = *c.sel.iter().next().unwrap();
        for s in [id, copy] {
            let n = c.doc.ops.iter().filter(|o| c.doc.op_shape_ids(o).contains(&s)).count();
            assert_eq!(n, 1, "scope {scope}: shape {s} is cut {n} times");
        }
        if scope == 3 {
            let b = gcarve_core::geom::bounds(&c.doc.find(copy).unwrap().c);
            assert_eq!(c.doc.ops[1].tab_points, [[b.x0 + 1.0, b.y0]], "the hand-placed tab went along");
            // and with a move
            c.transform_selection(&Affine::translate(3.0, 0.5));
            assert!((c.doc.ops[1].tab_points[0][0] - b.x0 - 4.0).abs() < 1e-9 && c.doc.ops[0].tab_points == [[2.0, 1.0]]);
        }
    }
    // kept to sheet 1, pasted on sheet 2
    let mut c = Canvas::default();
    let id = rect(&mut c, 1.0);
    c.doc.ops.push(Op { sheet_scope: 0, ..profile(&[id]) });
    let clip = gcarve_core::project::save_clip(&c.doc, &[id].into_iter().collect());
    c.doc.sheets.push(c.doc.material.clone());
    c.doc.set_active_sheet(1);
    gcarve_core::project::load_clip(&clip, &mut c.doc, pt(0.0, 0.0));
    assert_eq!(c.doc.ops[1].sheet_scope, 1);
}

#[test]
fn an_ungrouped_groups_toolpath_never_takes_the_next_group() {
    let mut c = Canvas::default();
    let ids: Vec<i32> = (0..4).map(|k| rect(&mut c, 3.0 * k as f64)).collect();
    pick(&mut c, &ids[..2]);
    c.group_selection();
    let g = c.doc.find(ids[0]).unwrap().group;
    c.doc.ops.push(Op { group_scope: g, ..profile(&[]) });
    c.ungroup_selection();
    assert_eq!(c.doc.op_shape_ids(&c.doc.ops[0]), ids[..2]);
    pick(&mut c, &ids[2..]);
    c.group_selection();
    assert_eq!(c.doc.op_shape_ids(&c.doc.ops[0]), ids[..2]);
}

#[test]
fn nesting_never_puts_parts_on_top_of_another_sheets() {
    let mut c = Canvas::default();
    (c.doc.material.w, c.doc.material.h) = (12.0, 12.0);
    c.doc.sync_sheet();
    c.doc.sheets.push(c.doc.material.clone());
    c.doc.set_active_sheet(1);
    let there = c.doc.add(make_rect(1.0, 1.0, 11.0, 11.0), None);
    c.doc.set_active_sheet(0);
    let ids: Vec<i32> = (0..2).map(|_| c.doc.add(make_rect(0.0, 0.0, 9.0, 9.0), None)).collect();
    pick(&mut c, &ids);
    c.nest_selection_sheets(0.25, 0.5, 90, 0);
    let on = |id: i32| c.doc.find(id).unwrap().sheet;
    assert!(on(there) == 1 && ids.iter().all(|id| on(*id) != 1) && c.doc.sheets.len() == 3, "{:?}", ids.iter().map(|i| on(*i)).collect::<Vec<_>>());
}

#[test]
fn undo_gives_a_removed_sheets_pictures_back() {
    let mut d = gcarve_core::document::Document::default();
    d.sheets.push(d.material.clone());
    d.sheets.push(d.material.clone());
    d.pictures.push(Picture { sheet: 2, w: 1.0, h: 1.0, data: "x".into(), ..Default::default() });
    let was = d.pictures.clone();
    for (what, i) in [("before it", 0), ("its own", 2)] {
        d.checkpoint();
        d.remove_sheet(i);
        let gone = d.pictures.clone();
        assert_ne!(gone, was);
        d.undo();
        assert_eq!(d.pictures, was, "{what}");
        d.redo();
        assert_eq!(d.pictures, gone, "{what}, again");
        d.undo();
    }
    d.checkpoint();
    d.move_sheet(2, 0);
    assert_eq!(d.pictures[0].sheet, 0);
    d.undo();
    assert_eq!(d.pictures, was);
    // another edit's undo leaves pictures alone
    d.checkpoint();
    d.pictures.clear();
    d.undo();
    assert!(d.pictures.is_empty());
}

/// ⌘W with Export or Job Setup up: the window goes with its drawing, or OK would write one drawing's into the other.
#[test]
fn windows_about_a_drawing_close_with_it() {
    let mut h = app();
    h.state_mut().test_open("showcase.tlp", include_bytes!("../../../samples/showcase.tlp"));
    h.run_steps(4);
    for id in ["export", "board", "tools", "reliefs"] {
        h.state_mut().new_tab();
        rect(&mut h.state_mut().canvas, 1.0);
        h.state_mut().canvas.doc.ops.push(profile(&[1]));
        h.state_mut().canvas.dirty = false;
        h.state_mut().test_push(id);
        h.run_steps(3);
        let up = |a: &App| [a.export.is_some(), a.cam.job.is_some(), a.cam.tools.is_some(), a.cam.relief.is_some()].iter().filter(|b| **b).count();
        assert_eq!(up(h.state()), 1, "{id}");
        h.state_mut().test_push("closetab");
        h.run_steps(2);
        assert_eq!(up(h.state()), 0, "{id} is still open over another drawing");
    }
}

#[test]
fn the_answer_to_save_changes_is_about_the_drawing_asked_about() {
    let mut h = app();
    let dir = std::env::temp_dir().join(format!("gcarve-review-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (a, b) = (dir.join("a.tlp"), dir.join("b.tlp"));
    let s = h.state_mut();
    rect(&mut s.canvas, 1.0);
    s.test_file("a", a.to_str());
    let first = s.doc_id;
    s.confirm = Some(Pending::CloseTab(first));
    s.new_tab();
    rect(&mut s.canvas, 5.0);
    s.test_file("b", b.to_str());
    let ctx = egui::Context::default();
    s.confirm = None;
    s.resolve(Pending::CloseTab(first), &ctx, true);
    assert!(a.exists() && !b.exists(), "the other drawing was saved, and this one closed unsaved");
    assert!(s.name == "b" && s.canvas.dirty);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_late_cloud_answer_never_lands_on_the_blank_drawing_after_it() {
    let mut h = app();
    let s = h.state_mut();
    rect(&mut s.canvas, 1.0);
    s.test_cloud_sent("p1", "Sign");
    s.drop_current_tab();
    s.test_cloud_landed("p1", "Sign");
    assert_eq!(s.cloud_id, "", "the next Save would write a blank drawing over the project");
}

#[test]
fn a_cancelled_quit_throws_nothing_away() {
    let mut h = app();
    let s = h.state_mut();
    rect(&mut s.canvas, 1.0);
    let ctx = egui::Context::default();
    s.canvas.dirty = true;
    s.resolve(Pending::Quit, &ctx, false);
    assert!(s.canvas.dirty, "discarded before the quit is certain");
    assert_eq!(s.next_unsaved(), None, "not asked twice in one quit");
    s.quit_discard.clear(); // Cancel at the next drawing
    assert_eq!(s.next_unsaved(), Some(0));
}

#[test]
fn an_air_cut_after_a_folder_export_covers_every_toolpath() {
    let mut h = app();
    h.state_mut().test_open("showcase.tlp", include_bytes!("../../../samples/showcase.tlp"));
    h.run_steps(4);
    let s = h.state_mut();
    s.test_op_folder(0, "Holes");
    s.test_push("exportgroup:Holes");
    h.run_steps(2);
    let one = h.state().export.as_ref().unwrap().names.len();
    h.state_mut().export = None;
    h.state_mut().test_push("aircut");
    h.run_steps(2);
    assert!(h.state().export.as_ref().unwrap().names.len() > one);
}

#[test]
fn a_progress_run_never_answers_for_another_drawing() {
    let mut h = app();
    let s = h.state_mut();
    let id = rect(&mut s.canvas, 1.0);
    s.canvas.doc.ops.push(profile(&[id]));
    s.gen_step = Some(GenStep::new(&s.canvas.doc, None, vec![true], s.canvas.rev));
    s.new_tab();
    assert!(s.gen_step.is_none(), "switching tabs");
    s.gen_step = Some(GenStep::new(&s.canvas.doc, None, vec![true], s.canvas.rev));
    s.full_gen();
    assert!(s.gen_step.is_none(), "its card stays up after an export");
}

#[test]
fn an_open_toolpath_form_follows_deleted_bits_and_closes_when_undo_changes_the_list() {
    let mut h = app();
    let s = h.state_mut();
    let id = rect(&mut s.canvas, 1.0);
    s.canvas.doc.tools = ["A", "B", "C"].iter().map(|n| Bit { name: (*n).into(), ..Default::default() }).collect();
    s.canvas.doc.ops = vec![Op { name: "one".into(), ..profile(&[id]) }, Op { name: "two".into(), tool: 2, clear_tool: 1, ..profile(&[id]) }];
    s.canvas.mutated();
    s.test_edit_op(1);
    let f = s.cam.op.as_mut().unwrap();
    f.bit_removed(0);
    assert_eq!((f.op.tool, f.op.clear_tool), (1, 0));
    // toolpath "one" deleted, "two" opened as number 0, then the deletion undone
    s.canvas.doc.checkpoint();
    s.canvas.doc.ops.remove(0);
    s.canvas.mutated();
    s.test_edit_op(0);
    s.test_push("undo");
    h.run_steps(2);
    assert!(!h.state().test_op_open(), "OK would write \"two\" over \"one\"");
    assert_eq!(h.state().canvas.doc.ops.len(), 2);
}

/// (The parts are found by the layer name in the person's language. Not tested in another one: the language is one for
/// the whole test process, and the other tests look for English words.)
#[test]
fn a_picked_cut_list_loses_its_byte_order_mark_and_is_nested() {
    let mut h = app();
    h.state_mut().files.test_picked(files::Picked { name: "teile.csv".into(), bytes: "\u{feff}Part,Length,Width,Qty\nSide,30,11,2\n".as_bytes().to_vec(), path: None, import: false });
    h.run_steps(6);
    let d = &h.state().canvas.doc;
    assert!(!d.shapes.is_empty(), "{}", h.state().message);
    assert!(d.shapes.iter().all(|s| gcarve_core::geom::bounds(&s.c).y0 < d.material.h), "the parts still lie above the board");
    assert!(d.texts.iter().any(|t| t.text.contains("Side")), "{:?}", d.texts.iter().map(|t| &t.text).collect::<Vec<_>>());
}

/// Tab to Cancel, then Enter: that is Cancel.
#[test]
fn enter_on_cancel_cancels() {
    use egui_kittest::kittest::Queryable;
    let mut h = app();
    let t = h.state().canvas.doc.material.t;
    h.state_mut().test_push("board");
    h.run_steps(3);
    h.state_mut().cam.job.as_mut().unwrap().test_thickness(1.25);
    h.run_steps(2);
    h.get_by_label("Cancel").focus();
    h.run_steps(2);
    assert!(h.get_by_label("Cancel").is_focused());
    h.key_press(egui::Key::Enter);
    h.run_steps(3);
    assert!(h.state().cam.job.is_none(), "still open");
    assert_eq!(h.state().canvas.doc.material.t, t, "Cancel applied the new thickness");
}

#[test]
fn a_gcode_style_picked_after_a_machine_is_kept() {
    use egui_kittest::kittest::Queryable;
    let mut h = app();
    h.set_size(egui::vec2(1400.0, 1600.0)); // the row must be in view
    h.state_mut().test_push("board");
    h.run_steps(4);
    h.state_mut().cam.job.as_mut().unwrap().post = Some("mach3-in".into());
    h.get_by_label("Choose…").click_accesskit();
    h.run_steps(6);
    assert!(h.state().cam.posts.is_some(), "the list of styles is open");
    assert_eq!(h.state().canvas.doc.material.post, "mach3-in", "the list starts from the machine's");
    h.state_mut().canvas.doc.material.post = "grbl-in".into(); // a click in the list
    h.state_mut().canvas.doc.sync_sheet();
    h.state_mut().cam.posts = None;
    let s = h.state_mut();
    assert!(s.cam.job.as_ref().unwrap().post.is_none(), "OK would put the machine's back");
}

#[test]
fn what_is_no_picture_is_called_that() {
    let e = image::load_from_memory(b"0\nSECTION\n").unwrap_err();
    let t = files::picture_error("part.dxf", b"0\nSECTION\n", &e);
    assert!(t.contains("not a picture") && t.contains("PNG"), "{t}");
}

#[test]
fn esc_never_throws_the_restored_work_away() {
    let mut h = app();
    rect(&mut h.state_mut().canvas, 1.0);
    h.state_mut().test_recovery("Door");
    h.run_steps(3);
    h.key_press(egui::Key::Escape);
    h.run_steps(3);
    assert!(h.state().recover.is_some());
    h.key_press(egui::Key::Enter);
    h.run_steps(3);
    assert!(h.state().recover.is_none() && h.state().name == "Door");
}

/// egui wakes a hair before the time asked for: the copy due then has to ask again, or it waits for the next mouse move.
#[test]
fn the_safety_copy_is_written_without_another_mouse_move() {
    let mut h = app();
    let s = h.state_mut();
    rect(&mut s.canvas, 1.0);
    s.canvas.dirty = true;
    (s.recover_at, s.recover_rev) = (Some(3.0), s.canvas.rev);
    let ctx = egui::Context::default();
    let mut wait = |t: f64| {
        let mut out = ctx.run_ui(egui::RawInput { time: Some(t), ..Default::default() }, |ui| s.recover_tick(&ui.ctx().clone()));
        out.textures_delta.clear();
        (s.recover_at.is_some(), out.viewport_output[&egui::ViewportId::ROOT].repaint_delay)
    };
    wait(0.5);
    wait(0.6); // (the first frames ask for repaints of their own)
    let (waiting, again) = wait(2.98);
    assert!(waiting && again < std::time::Duration::from_secs(1), "nobody wakes it: {again:?}");
    assert!(!wait(3.01).0, "written");
}

#[test]
fn a_quit_right_after_a_change_loses_nothing() {
    let mut h = app();
    h.state_mut().test_push("tools");
    h.run_steps(3);
    let ctx = h.ctx.clone();
    let s = h.state_mut();
    s.test_account("pro");
    s.lib_ready = true;
    s.lib_pushed = crate::library::rev();
    s.prefs_push_at = Some(1e9); // a setting changed a moment ago
    assert!(!s.cloud.saving());
    let rev = crate::library::rev();
    s.cam.tools.as_mut().unwrap().test_flutes("7");
    s.finish_before_quit(&ctx);
    assert_eq!(s.canvas.doc.tools[0].flutes, 7, "still being typed");
    assert!(crate::library::rev() > rev && s.lib_pushed == crate::library::rev(), "the library file and the account");
    assert!(s.prefs_push_at.is_none() && s.cloud.saving(), "the quit waits for both");
}
