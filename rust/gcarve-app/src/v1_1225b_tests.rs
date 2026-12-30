//! The second review before 1.0 (2026-12-25): "look for show stopping errors in typical actions". Each test does the action.
use super::*;
use egui_kittest::kittest::Queryable;
use gcarve_core::document::{Op, OpType};
use gcarve_core::geom::{bounds, make_rect, pt, Affine};

type H = egui_kittest::Harness<'static, App>;

fn app() -> H {
    crate::ui_e2e::sandbox();
    let mut h: H = egui_kittest::Harness::builder().with_size(egui::vec2(1400.0, 900.0)).with_max_steps(400).build_eframe(|cc| App::new(cc));
    h.run_steps(4);
    h
}
fn profile(name: &str, ids: &[i32]) -> Op {
    Op { kind: OpType::Profile, name: name.into(), shape_ids: ids.to_vec(), depth: 0.25, tool: 0, ..Default::default() }
}
fn wait(h: &mut H, done: impl Fn(&App) -> bool) {
    for _ in 0..200 {
        h.run_steps(1);
        if done(h.state()) {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    panic!("never happened: {}", h.state().message);
}

/// Jobs › New project with the name of a project that is there replaced it with an empty one, unasked.
#[test]
fn a_new_project_in_a_job_never_replaces_one() {
    let dir = std::env::temp_dir().join(format!("gcarve-job-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("Door.tlp"), b"my work").unwrap();
    let mut j = crate::jobs::Jobs::load(); // (frozen: nothing of the real settings)
    assert!(j.new_project(&dir, "Door").is_none() && j.status.contains("Door"), "{}", j.status);
    assert_eq!(std::fs::read(dir.join("Door.tlp")).unwrap(), b"my work");
    let p = j.new_project(&dir, "../A/C sign?").unwrap();
    assert_eq!((p.parent(), p.exists()), (Some(dir.as_path()), true), "{p:?}");
    std::fs::remove_dir_all(dir).unwrap();
}

/// A drawing whose own G-code style is not on this computer was written as WinCNC under the old style's name.
#[test]
fn an_unknown_gcode_style_is_said_before_the_export() {
    let mut h = app();
    let a = h.state_mut();
    let id = a.canvas.doc.add(make_rect(1.0, 1.0, 9.0, 9.0), None);
    a.canvas.doc.ops.push(profile("Cut", &[id]));
    a.canvas.mutated();
    a.run(&egui::Context::default(), "export");
    assert!(!a.export.take().unwrap().issues.iter().any(|i| i.contains("not on this computer")));
    a.canvas.doc.material.post = "my-uploaded-post".into();
    a.canvas.doc.sync_sheet();
    a.canvas.mutated();
    a.run(&egui::Context::default(), "export");
    let first = a.export.as_ref().unwrap().issues[0].clone();
    assert!(first.contains("my-uploaded-post") && first.contains("not on this computer"), "{first}");
}

/// No connection: the starter project said nothing at all, Share stayed on "Sharing…" for good.
#[test]
fn what_was_asked_of_the_account_and_failed_is_said() {
    let mut h = app();
    h.state_mut().cloud.base = "http://127.0.0.1:9".into();
    let ctx = h.ctx.clone();
    h.state_mut().run(&ctx, "sample:welcome-sign");
    wait(&mut h, |a| a.cloud.busy == 0 && !a.cloud.asked);
    assert!(h.state().message.contains("Can't reach"), "{}", h.state().message);
    // Share: can be pressed again
    let a = h.state_mut();
    let mut d = dialogs::community::ShareDialog::new(&a.canvas.doc, "x");
    assert!(!d.test_sending());
    a.cam.share = Some(d);
    a.cloud.community_share(&ctx, serde_json::json!({}));
    wait(&mut h, |a| a.cloud.busy == 0 && !a.cloud.asked);
    assert!(!h.state_mut().cam.share.as_mut().unwrap().test_sending(), "still on Sharing…");
    // signed out offline: the next person at this computer isn't in the account
    let a = h.state_mut();
    a.cloud.user = Some(serde_json::from_str(r#"{"email":"a@example.com"}"#).unwrap());
    a.cloud.sign_out(&ctx);
    assert!(a.cloud.user.is_none());
}

/// The form of toolpath B open, a shape deleted (toolpath A goes with it), OK: B's form was written over C.
#[test]
fn an_open_toolpath_form_is_saved_into_its_own_toolpath() {
    let mut h = app();
    let ids: Vec<i32> = (0..3).map(|k| h.state_mut().canvas.doc.add(make_rect(k as f64 * 5.0, 1.0, k as f64 * 5.0 + 3.0, 4.0), None)).collect();
    for (n, id) in ["A", "B", "C"].iter().zip(&ids) {
        h.state_mut().canvas.doc.ops.push(profile(n, &[*id]));
    }
    h.state_mut().canvas.mutated();
    h.state_mut().shell.push("opedit:1");
    h.run_steps(4);
    h.state_mut().cam.op.as_mut().expect("form").op.climb ^= true;
    let climb = h.state().cam.op.as_ref().unwrap().op.climb;
    h.state_mut().canvas.sel = [ids[0]].into();
    h.state_mut().canvas.delete_selected();
    h.run_steps(3);
    h.get_by_label("OK").click();
    h.run_steps(4);
    let ops = &h.state().canvas.doc.ops;
    assert_eq!(ops.iter().map(|o| (o.name.as_str(), o.shape_ids.clone())).collect::<Vec<_>>(), [("B", vec![ids[1]]), ("C", vec![ids[2]])]);
    assert_eq!((ops[0].climb, ops[1].climb), (climb, !climb));
    // its own shapes deleted: the form closes, nothing is written
    h.state_mut().shell.push("opedit:0");
    h.run_steps(4);
    h.state_mut().canvas.sel = [ids[1]].into();
    h.state_mut().canvas.delete_selected();
    h.run_steps(3);
    assert!(h.state().cam.op.is_none() && h.state().canvas.doc.ops.len() == 1 && h.state().canvas.doc.ops[0].name == "C");
}

/// Duplicate put every copy on one layer: a toolpath for a whole layer cut a door's panel through.
#[test]
fn a_duplicate_stays_on_its_layers() {
    let mut c = Canvas::default();
    let (o, p) = (c.doc.layer_named("Door outlines"), c.doc.layer_named("Door panels"));
    let a = c.doc.add(make_rect(0.0, 0.0, 10.0, 20.0), Some(o));
    let b = c.doc.add(make_rect(2.0, 2.0, 8.0, 18.0), Some(p));
    c.sel = [a, b].into();
    c.duplicate();
    let on = |l: i32| c.doc.shapes.iter().filter(|s| s.layer == l).map(|s| bounds(&s.c).w().round()).collect::<Vec<_>>();
    assert_eq!((on(o), on(p)), (vec![10.0, 10.0], vec![6.0, 6.0]));
}

/// Unsaved work in another tab was not in the safety copy: a crash took it.
#[test]
fn every_unsaved_tab_is_in_the_safety_copy() {
    let mut h = app();
    let a = h.state_mut();
    a.canvas.doc.add(make_rect(0.0, 0.0, 1.0, 1.0), None);
    a.canvas.mutated();
    a.name = "First \"one\"".into();
    assert_eq!(App::copied_drawings("x", &a.safety_copy()).len(), 1);
    a.new_tab();
    a.canvas.doc.add(make_rect(0.0, 0.0, 2.0, 2.0), None);
    a.canvas.doc.add(make_rect(0.0, 0.0, 3.0, 3.0), None);
    a.canvas.mutated();
    a.name = "Second".into();
    let copy = a.safety_copy();
    let l = App::copied_drawings("Second", &copy);
    assert_eq!(l.iter().map(|(n, j)| (n.as_str(), project::load_project(j).unwrap().shapes.len())).collect::<Vec<_>>(), [("First \"one\"", 1), ("Second", 2)]);
    // and both come back
    let mut h = app();
    h.state_mut().recover = Some(crate::recover::Recovery { name: "Second".into(), time_ms: 0.0, json: copy });
    h.run_steps(3);
    h.get_by_label("Restore").click();
    h.run_steps(4);
    let a = h.state();
    assert_eq!((a.tabs.len(), a.canvas.doc.shapes.len(), a.canvas.dirty), (2, 2, true), "{}", a.message);
}

/// Job Setup: a unit or sheet change on the way applied what was typed, and Cancel left it so.
#[test]
fn cancel_in_job_setup_gives_everything_back() {
    let mut h = app();
    let was = (h.state().canvas.doc.sheets.len(), h.state().canvas.doc.material.clone(), h.state().canvas.doc.bare_unit_in);
    h.state_mut().shell.push("job");
    h.run_steps(4);
    h.state_mut().cam.job.as_mut().unwrap().test_sheet = Some(-1);
    h.run_steps(4);
    assert_eq!(h.state().canvas.doc.sheets.len(), was.0 + 1);
    h.get_by_label("Cancel").click();
    h.run_steps(4);
    let d = &h.state().canvas.doc;
    assert_eq!((d.sheets.len(), &d.material, d.bare_unit_in), (was.0, &was.1, was.2));
    // the unit is one undo step with the board
    let mut d = gcarve_core::document::Document::default();
    d.checkpoint();
    d.bare_unit_in = 1.0 / 25.4;
    d.undo();
    assert_eq!(d.bare_unit_in, 1.0);
}

#[test]
fn toolpaths_follow_what_happens_to_their_shapes() {
    let mut c = Canvas::default();
    let ids: Vec<i32> = (0..3).map(|k| c.doc.add(make_rect(k as f64 * 5.0, k as f64, k as f64 * 5.0 + 3.0, k as f64 + 3.0), None)).collect();
    // grouped again with one more: a toolpath on the group cut nothing
    c.sel = [ids[0], ids[1]].into();
    c.group_selection();
    let g = c.doc.find(ids[0]).unwrap().group;
    c.doc.ops.push(Op { group_scope: g, ..profile("Group", &[]) });
    c.sel = ids.iter().copied().collect();
    c.group_selection();
    assert_eq!(c.doc.op_shape_ids(&c.doc.ops[0]).len(), 3);
    c.ungroup_selection();
    // tabs placed by hand go along with Align, a typed X and a move along the edge they sit on
    let mut c = Canvas::default();
    let (a, b) = (c.doc.add(make_rect(0.0, 0.0, 3.0, 3.0), None), c.doc.add(make_rect(10.0, 5.0, 12.0, 6.0), None));
    c.doc.ops.push(Op { tab_points: vec![[11.0, 5.0]], ..profile("Tabs", &[b]) });
    c.sel = [b].into();
    c.sel_changed();
    c.transform_selection(&Affine::translate(0.5, 0.0));
    assert_eq!(c.doc.ops[0].tab_points, [[11.5, 5.0]]);
    c.set_selection_field("x", "20", false);
    assert_eq!(c.doc.ops[0].tab_points, [[21.0, 5.0]]);
    c.sel = [a, b].into();
    c.sel_changed();
    c.align_objects("bottom");
    assert_eq!(c.doc.ops[0].tab_points, [[21.0, 0.0]]);
    // a size of 0 is refused, nothing moves
    c.sel = [b].into();
    c.sel_changed();
    let (n, r) = (c.doc.find(b).unwrap().c.clone(), c.doc.can_undo());
    c.set_selection_field("w", "0", false);
    assert_eq!((c.doc.find(b).unwrap().c == n, c.doc.can_undo()), (true, r));
    let _ = pt(0.0, 0.0);
}

/// Only the open sheet's board followed a renamed variable.
#[test]
fn a_renamed_variable_is_renamed_on_every_sheet() {
    let mut c = Canvas::default();
    c.doc.variables.push(gcarve_core::document::Variable { name: "len".into(), expr: "30".into() });
    c.doc.sync_sheet();
    c.doc.sheets.push(c.doc.material.clone());
    c.doc.sheets[1].bind.insert("w".into(), "len + 2".into());
    c.rename_variable("len", "length");
    assert_eq!(c.doc.sheets[1].bind["w"], "length + 2");
}

/// Save pressed while signed out only said "Sign in", not why.
#[test]
fn save_signed_out_on_the_web_says_what_the_account_is_for() {
    let mut h = app();
    let ctx = h.ctx.clone();
    h.state_mut().save_to_cloud(&ctx);
    assert!(h.state().account.open && h.state().account.reason.contains("Download Project"));
}

/// The copy waited for 3 s without an edit: someone who worked on without a pause had none, and a crash took it all.
/// (GBurn's find, 2026-12-25)
#[test]
fn a_safety_copy_is_made_while_editing_goes_on() {
    let mut h = app();
    let a = h.state_mut();
    let ctx = egui::Context::default();
    let (mut kept, mut copies) = (a.recover_kept, 0);
    for k in 0..20 {
        a.canvas.doc.add(make_rect(k as f64, 0.0, k as f64 + 0.5, 1.0), None);
        a.canvas.mutated();
        ctx.run_ui(egui::RawInput { time: Some(100.0 + k as f64), ..Default::default() }, |ui| a.recover_tick(ui.ctx())).textures_delta.clear();
        copies += usize::from(std::mem::replace(&mut kept, a.recover_kept) != a.recover_kept);
    }
    assert!((4..=7).contains(&copies), "{copies} copies in 20 s of one edit a second");
}

/// GBurn's find: behind "Unsaved changes" Delete emptied the design, and Save then saved it so.
#[test]
fn keys_do_not_reach_the_drawing_behind_a_question() {
    let mut h = app();
    let id = h.state_mut().canvas.doc.add(make_rect(1.0, 1.0, 9.0, 9.0), None);
    h.state_mut().canvas.sel = [id].into();
    h.state_mut().canvas.mutated();
    let was = h.state().canvas.doc.shapes.clone();
    let press = |h: &mut H| {
        for k in [egui::Key::Delete, egui::Key::ArrowRight, egui::Key::Backspace] {
            h.key_press(k);
            h.run_steps(2);
        }
    };
    h.state_mut().shell.push("closetab");
    h.run_steps(2); // the question is on the screen
    assert!(h.state().confirm.is_some(), "asked: {}", h.state().canvas.dirty);
    press(&mut h);
    assert!(h.state().confirm.is_some(), "still asked");
    assert_eq!(h.state().canvas.doc.shapes, was);
    h.state_mut().confirm = None;
    h.state_mut().recover = Some(crate::recover::Recovery { name: "x".into(), time_ms: 0.0, json: "{}".into() });
    h.run_steps(1);
    press(&mut h);
    assert!(h.state().recover.is_some() && h.state().canvas.doc.shapes == was);
    h.state_mut().recover = None;
    h.run_steps(3);
    press(&mut h);
    assert!(h.state().canvas.doc.shapes.is_empty(), "without a question they do work");
}

/// A click on the words of a row (GBurn: only a row's empty part worked): every list of the app that picks something.
#[test]
fn a_click_on_the_words_of_a_row_picks_it() {
    let click = |h: &mut H, words: &str| {
        let at = h.get_all_by_label_contains(words).filter(|n| n.rect().width() > 1.0).map(|n| n.rect()).min_by(|a, b| a.area().total_cmp(&b.area())).unwrap_or_else(|| panic!("no {words}"));
        let pos = at.left_center() + egui::vec2(8.0, 0.0);
        h.event(egui::Event::PointerMoved(pos));
        h.run_steps(1);
        for pressed in [true, false] {
            h.event(egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() });
            h.run_steps(1);
        }
        h.run_steps(3);
    };
    let mut h = app();
    h.state_mut().shell.push("posts");
    h.run_steps(4);
    for c in "mach3".chars() {
        h.event(egui::Event::Text(c.to_string()));
    }
    h.run_steps(4);
    click(&mut h, "Mach3 / Mach4 (mm, .tap)");
    assert_eq!(h.state().canvas.doc.material.post, "mach3-mm", "G-code styles");
}

/// The keys everybody presses, in the whole window: each does its job (a change to the shared key table took some away
/// from another app, 2026-12-25).
#[test]
fn the_everyday_keys_do_their_job_in_the_window() {
    use egui::{Event, Key, Modifiers as M};
    let mut h = app();
    let ids: Vec<i32> = (0..2).map(|k| h.state_mut().canvas.doc.add(make_rect(k as f64 * 5.0, 1.0, k as f64 * 5.0 + 3.0, 4.0), None)).collect();
    h.state_mut().canvas.mutated();
    let n = |h: &H| h.state().canvas.doc.shapes.len();
    let key = |h: &mut H, k: Key, m: M| {
        h.key_press_modifiers(m, k);
        h.run_steps(3);
    };
    key(&mut h, Key::A, M::COMMAND);
    assert_eq!(h.state().canvas.sel.len(), 2, "Select All");
    // the system tells of the clipboard keys as events of their own
    h.event(Event::Copy);
    h.run_steps(2);
    let clip = h.state().canvas.clip.clone();
    h.event(Event::Paste(clip.clone()));
    h.run_steps(2);
    assert_eq!(n(&h), 4, "Copy, Paste");
    h.event(Event::Cut);
    h.run_steps(2);
    assert_eq!(n(&h), 2, "Cut");
    key(&mut h, Key::Z, M::COMMAND);
    assert_eq!(n(&h), 4, "Undo");
    key(&mut h, Key::Y, M::COMMAND);
    assert_eq!(n(&h), 2, "Redo with Y");
    key(&mut h, Key::Z, M::COMMAND);
    key(&mut h, Key::Z, M::COMMAND | M::SHIFT);
    assert_eq!(n(&h), 2, "Redo");
    h.state_mut().canvas.sel = [ids[0]].into();
    key(&mut h, Key::Delete, M::NONE);
    assert_eq!(n(&h), 1, "Delete");
    // Esc: a half-drawn line, then the selection; an open window first of all
    h.state_mut().canvas.tool = Tool::Polyline;
    h.state_mut().canvas.poly = vec![pt(0.0, 0.0), pt(1.0, 1.0)];
    h.state_mut().shell.push("prefs");
    h.run_steps(4);
    assert!(h.state().cam.prefs_open);
    key(&mut h, Key::Escape, M::NONE);
    assert!(!h.state().cam.prefs_open && h.state().canvas.poly.len() == 2, "Esc closes the window and only that");
    key(&mut h, Key::Escape, M::NONE);
    assert!(h.state().canvas.poly.is_empty(), "Esc ends the line");
    // Save writes the file it was opened from
    let file = std::env::temp_dir().join(format!("gcarve-keys-{}.tlp", std::process::id()));
    h.state_mut().project_path = Some(file.clone());
    assert!(h.state().canvas.dirty);
    key(&mut h, Key::S, M::COMMAND);
    let kept = files::project_text(&std::fs::read(&file).expect("Save wrote no file")).unwrap();
    assert!(!h.state().canvas.dirty && project::load_project(&kept).unwrap().shapes.len() == 1);
    std::fs::remove_file(file).unwrap();
}

/// Save to the account: a name, Enter, done. (Enter did nothing, and the window stayed open offering "Replace".)
#[test]
fn saving_to_the_account_is_a_name_and_enter() {
    let mut h = app();
    let ctx = h.ctx.clone();
    let a = h.state_mut();
    a.cloud.base = "http://127.0.0.1:9".into();
    a.cloud.user = Some(serde_json::from_str(r#"{"email":"a@example.com"}"#).unwrap());
    a.save_to_cloud(&ctx);
    wait(&mut h, |a| a.cloud.busy == 0);
    h.run_steps(3);
    for c in "Porch sign".chars() {
        h.event(egui::Event::Text(c.to_string()));
        h.run_steps(1);
    }
    assert_eq!(h.state().projects.name, "Porch sign", "typed over the old name");
    h.key_press(egui::Key::Enter);
    h.run_steps(3);
    let a = h.state();
    assert!(!a.projects.open, "the window goes");
    assert!(a.cloud_saving.iter().any(|s| s.name == "Porch sign") || a.message.contains("Can't reach"), "{}", a.message);
}

/// At laptop size every window's buttons are on the screen, also in a language with long words (Job Setup and the bits
/// were cut off on both sides, Export's Download was below the edge).
#[test]
fn windows_fit_a_small_screen() {
    crate::ui_e2e::sandbox();
    let mut h: H = egui_kittest::Harness::builder().with_size(egui::vec2(1024.0, 600.0)).with_max_steps(400).build_eframe(|cc| App::new(cc));
    h.run_steps(4);
    let id = h.state_mut().canvas.doc.add(make_rect(1.0, 1.0, 9.0, 9.0), None);
    h.state_mut().canvas.doc.ops.push(profile("Cut", &[id]));
    h.state_mut().canvas.mutated();
    for (cmd, button) in [("job", "Cancel"), ("tools", "Close"), ("export", "Cancel"), ("posts", "Close"), ("prefs", "Close")] {
        h.state_mut().shell.push(cmd);
        h.run_steps(8);
        let r = h.get_all_by_label(button).map(|n| n.rect()).next_back().unwrap_or_else(|| panic!("{cmd}: no {button}"));
        assert!(r.left() >= 0.0 && r.right() <= 1024.0 && r.top() >= 0.0 && r.bottom() <= 600.0, "{cmd}: {button} is at {r:?}");
        h.key_press(egui::Key::Escape);
        h.run_steps(4);
    }
    // a window whose words are wider than the screen scrolls sideways instead of losing both its ends
    let ctx = h.ctx.clone();
    let mut left = f32::NAN;
    for _ in 0..6 {
        ctx.run_ui(egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1024.0, 600.0))), ..Default::default() }, |ui| {
            crate::widgets::Dialog::new("Wide").id("wide-test").show(ui.ctx(), |ui| {
                left = ui.allocate_exact_size(egui::vec2(1400.0, 20.0), egui::Sense::hover()).0.left();
            });
        })
        .textures_delta
        .clear();
    }
    assert!(left >= 0.0, "it starts at {left}");
}

/// After one of three projects was deleted the window said "No cloud projects yet" (the delete's answer, an empty list,
/// came after the new list), and offline it said the same: a person reads that everything is gone. (GSketch's find)
#[test]
fn an_account_is_only_called_empty_when_it_is() {
    use std::io::{Read, Write};
    let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", server.local_addr().unwrap());
    let left = std::sync::Arc::new(std::sync::Mutex::new(vec!["a", "b", "c"]));
    std::thread::spawn(move || {
        for mut c in server.incoming().flatten() {
            let left = left.clone();
            std::thread::spawn(move || {
                let mut b = [0u8; 4096];
                let n = c.read(&mut b).unwrap_or(0);
                let head = String::from_utf8_lossy(&b[..n]).to_string();
                let body = if head.starts_with("DELETE") {
                    std::thread::sleep(std::time::Duration::from_millis(400)); // the slowest answer of all
                    left.lock().unwrap().retain(|i| !head.contains(&format!("/projects/{i} ")));
                    "{}".to_string()
                } else if head.contains("/api/projects ") {
                    let l: Vec<_> = left.lock().unwrap().iter().map(|i| serde_json::json!({"id": i, "name": i})).collect();
                    serde_json::json!({ "projects": l }).to_string()
                } else {
                    "{}".to_string()
                };
                let _ = write!(c, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
            });
        }
    });
    let mut h = app();
    let ctx = h.ctx.clone();
    let a = h.state_mut();
    a.cloud.base = base;
    a.cloud.user = Some(serde_json::from_str(r#"{"email":"a@example.com"}"#).unwrap());
    a.run(&ctx, "cloud");
    wait(&mut h, |a| a.cloud.projects.len() == 3 && a.cloud.busy == 0);
    h.state_mut().cloud.delete_project(&ctx, "b");
    for _ in 0..200 {
        h.run_steps(1);
        assert!(!h.state().cloud.projects.is_empty() && !h.state().cloud.no_projects(), "two are left");
        if h.state().cloud.busy == 0 {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert_eq!(h.state().cloud.projects.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(), ["a", "c"]);
    // no connection: not "none"
    let mut h = app();
    let a = h.state_mut();
    a.cloud.base = "http://127.0.0.1:9".into();
    a.cloud.user = Some(serde_json::from_str(r#"{"email":"a@example.com"}"#).unwrap());
    a.run(&ctx, "cloud");
    assert!(!a.cloud.no_projects(), "not known yet");
    wait(&mut h, |a| a.cloud.busy == 0);
    assert!(!h.state().cloud.no_projects() && h.state().projects.open);
}

/// A window of parts: `n` different curved ones, in a row above the board.
fn curved(c: &mut Canvas, n: usize) -> Vec<i32> {
    (0..n).map(|i| {
        let p: Vec<_> = (0..32).map(|k| { let t = k as f64 * std::f64::consts::TAU / 32.0; let r = 1.4 + 0.02 * i as f64 + 0.35 * (t * (2 + i % 5) as f64).sin(); pt(i as f64 * 5.0 + 3.0 + r * t.cos(), 60.0 + r * t.sin()) }).collect();
        c.doc.add(gcarve_core::geom::make_polyline(&p, true), None)
    }).collect()
}

/// Nesting in steps gives what the command gives at once (several sheets, mirrored, any corner, one undo step), and
/// Cancel leaves everything. (GBurn's ticket 515: the window stood still for minutes)
#[test]
fn nesting_in_steps_is_the_same_and_can_be_stopped() {
    use crate::edit_ops::{NestAsk, NestRun};
    let board = |sheets: bool| {
        let mut c = Canvas::default();
        (c.doc.material.w, c.doc.material.h) = (10.0, 8.0);
        c.doc.sync_sheet();
        c.sel = curved(&mut c, 9).into_iter().collect();
        c.sel_changed();
        c.nest_mirror = sheets;
        c
    };
    for (sheets, corner, rot) in [(true, 0, 90), (true, 3, 0), (false, 1, 90)] {
        let ask = NestAsk { gap: 0.25, margin: 0.25, rot, corner, sheets };
        let mut at_once = board(sheets);
        if sheets { at_once.nest_selection_sheets(0.25, 0.25, rot, corner); } else { at_once.nest_selection(0.25, 0.25, rot, corner); }
        let mut c = board(sheets);
        let (before, rev) = (c.doc.shapes.clone(), c.rev);
        let mut run = NestRun::new(&c, ask);
        let mut last = 0;
        while !run.work(&c, 0) {
            let (done, all) = run.progress();
            assert!(done >= last && done <= all && all == 9, "{done} of {all}, {last} before");
            last = done;
            assert!(c.doc.shapes == before && c.rev == rev && !c.doc.can_undo(), "nothing moves before the end");
        }
        run.finish(&mut c);
        assert_eq!((c.doc.sheets.len(), &c.doc.shapes, &c.status), (at_once.doc.sheets.len(), &at_once.doc.shapes, &at_once.status));
        assert!(sheets == (c.doc.sheets.len() > 1) && c.nest_known.is_none());
    }
    // copies go through several plans: the bar does not stand at the end after the first one
    let mut c = Canvas::default();
    let ell: Vec<_> = [(0., 0.), (5., 0.), (5., 1.), (1., 1.), (1., 4.), (0., 4.)].iter().map(|&(x, y)| pt(x, y)).collect();
    c.sel = (0..20).map(|_| c.doc.add(gcarve_core::geom::make_polyline(&ell, true), None)).collect();
    c.sel_changed();
    let mut run = NestRun::new(&c, NestAsk { gap: 0.25, margin: 0.25, rot: 90, corner: 0, sheets: false });
    let mut seen = Vec::new();
    while !run.work(&c, 0) { seen.push(run.progress().0); }
    assert!(seen.is_sorted() && seen[seen.len() / 2] < 16 && *seen.last().unwrap() >= 19, "{seen:?}");
    // in the window: a bar and Cancel, Esc too; then through to the end
    let mut h = app();
    let ids = curved(&mut h.state_mut().canvas, 90);
    let t = std::time::Instant::now();
    h.state_mut().canvas.sel = ids.into_iter().collect();
    h.state_mut().canvas.mutated();
    let before = h.state().canvas.doc.shapes.clone();
    h.state_mut().shell.push("nest");
    h.run_steps(4);
    for cancel in ["button", "esc"] {
        h.get_by_label("OK").click();
        h.run_steps(3);
        assert!(h.query_by_label_contains("of 90 parts").is_some(), "the window says how far it is");
        if cancel == "esc" { h.key_press(egui::Key::Escape) } else { h.get_by_label("Cancel").click() }
        h.run_steps(3);
        assert!(h.state().canvas.doc.shapes == before && h.query_by_label("OK").is_some(), "{cancel}: nothing moved, the window is still there");
    }
    h.get_by_label("OK").click();
    while t.elapsed().as_secs() < 240 {
        h.run_steps(1);
        if h.query_by_label("Cancel").is_none() {
            break;
        }
    }
    let a = h.state();
    let said = format!("{} {} {}", a.canvas.status, a.status, a.message);
    assert!(a.canvas.doc.shapes != before, "never finished: {said}");
    assert!(said.contains("Nested 90"), "{said}");
}

// ---- ticket #415 (2026-12-28) ----

/// right or left click at a place, as a mouse does it
fn mouse(h: &mut H, at: egui::Pos2, button: egui::PointerButton) {
    h.event(egui::Event::PointerMoved(at));
    h.run_steps(2);
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton { pos: at, button, pressed, modifiers: Default::default() });
        h.run_steps(2);
    }
    h.run_steps(3);
}
fn typed(h: &mut H, text: &str) {
    h.event(egui::Event::Text(text.into()));
    h.run_steps(2);
}
/// Corner + Trough with one bit, Lettering + Gingerbread with another, the Toolpaths tab open
fn cutting_board() -> H {
    let mut h = app();
    let a = h.state_mut();
    a.canvas.doc.tools = ["Mill", "Ball"].iter().map(|n| gcarve_core::document::Tool { name: (*n).into(), diameter: 0.25, feed_xy: 100.0, feed_z: 30.0, stepdown: 0.25, ..Default::default() }).collect();
    for (i, n) in ["Corner", "Trough", "Lettering", "Gingerbread"].into_iter().enumerate() {
        let id = a.canvas.doc.add(make_rect(1.0 + 5.0 * i as f64, 1.0, 4.0 + 5.0 * i as f64, 4.0), None);
        a.canvas.doc.ops.push(Op { tool: (i / 2) as i32, ..profile(n, &[id]) });
    }
    a.canvas.mutated();
    a.run(&egui::Context::default(), "toolpaths");
    h.run_steps(4);
    let tab = h.query_all_by_label("Toolpaths").map(|n| n.rect()).max_by(|a, b| a.left().total_cmp(&b.left())).unwrap();
    mouse(&mut h, tab.center(), egui::PointerButton::Primary);
    h
}

#[test]
fn the_name_boxes_in_the_toolpath_menus_take_a_click_and_the_keyboard() {
    for click in [true, false] {
        let mut h = cutting_board();
        let link = h.get_by_label("+ New folder").rect();
        // the four rows (36 high) stand just above the link
        let row = |k: f32| egui::pos2(link.left() + 60.0, link.top() - 6.0 - 36.0 * (4.0 - k) + 18.0);
        mouse(&mut h, row(1.0), egui::PointerButton::Secondary);
        assert!(h.query_by_label("Edit…").is_some(), "the menu is up");
        let boxes = |h: &H| h.query_all_by_role(egui::accesskit::Role::TextInput).map(|n| n.rect()).max_by(|a, b| a.width().total_cmp(&b.width())); // (the zoom box is narrow)
        if click {
            let at = boxes(&h).unwrap().center();
            mouse(&mut h, at, egui::PointerButton::Primary);
            assert!(h.query_by_label("Edit…").is_some(), "a click into the box shut the menu");
        }
        typed(&mut h, "Second");
        h.key_press(egui::Key::Enter);
        h.run_steps(4);
        let folders = |h: &H| h.state().canvas.doc.ops.iter().map(|o| o.op_group.clone()).collect::<Vec<_>>();
        assert_eq!(folders(&h), ["", "Second", "", ""], "click {click}");
        assert!(h.query_by_label("Edit…").is_none(), "and the menu is gone");
        // the folder's own menu: its name
        let head = h.get_by_label("Second (1)").rect();
        mouse(&mut h, egui::pos2(head.left() + 60.0, head.center().y), egui::PointerButton::Secondary);
        assert!(h.query_by_label("Rename folder").is_some());
        if click {
            let at = boxes(&h).unwrap().center();
            mouse(&mut h, at, egui::PointerButton::Primary);
            h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
            h.run_steps(2);
        }
        typed(&mut h, "Juice groove");
        h.key_press(egui::Key::Enter);
        h.run_steps(4);
        assert_eq!(folders(&h), ["", "Juice groove", "", ""], "click {click}");
    }
}

/// what the open export window would write: (file name, toolpaths in it)
fn planned(h: &H) -> Vec<(String, String)> {
    let d = h.state().export.as_ref().expect("the export window");
    d.names.iter().cloned().zip(d.plan.iter().map(|p| p.1.split("  ·  ").next().unwrap().to_string())).collect()
}
fn inside(h: &H) -> Vec<String> {
    planned(h).into_iter().map(|p| p.1).collect()
}
fn command(h: &mut H, id: &str) {
    h.state_mut().run(&egui::Context::default(), id);
    h.run_steps(4);
}

#[test]
fn a_toolpath_switched_off_is_not_ticked_in_the_export_window_and_its_eye_is_saved() {
    let mut h = cutting_board();
    h.state_mut().canvas.dirty = false;
    let link = h.get_by_label("+ New folder").rect();
    // the eyes of the last three rows, with the mouse
    for k in 1..4 {
        mouse(&mut h, egui::pos2(1400.0 - 24.0, link.top() - 6.0 - 36.0 * (4 - k) as f32 + 18.0), egui::PointerButton::Primary);
    }
    let a = h.state();
    assert_eq!(a.canvas.doc.ops.iter().map(|o| o.visible).collect::<Vec<_>>(), [true, false, false, false]);
    assert!(a.canvas.dirty, "what is cut has changed: closing asks to save it");
    command(&mut h, "export");
    assert_eq!(inside(&h), ["Corner"]);
    assert!(planned(&h)[0].0.contains("_Corner_"), "the name says it is a part of the job: {:?}", planned(&h));
    assert!(h.query_by_label_contains("Not in the files (3): Trough, Lettering, Gingerbread").is_some());
    // ticked by hand: in, whatever its eye says
    h.get_by_label_contains("Lettering  ·  Ball").click();
    h.run_steps(3);
    assert_eq!(inside(&h), ["Corner", "Lettering"]);
    h.get_by_label("Tick all").click();
    h.run_steps(3);
    assert_eq!(inside(&h), ["Corner, Trough", "Lettering, Gingerbread"]);
    assert!(h.query_by_label_contains("Not in the files").is_none());
    assert!(!h.state().canvas.doc.ops[1].visible, "the ticks don't touch the list");
    // every box stays under the mouse, however many files a tick adds or takes away
    let places = |h: &H| ["Corner  ·  Mill", "Gingerbread  ·  Ball", "One file per toolpath"].map(|n| h.get_by_label_contains(n).rect());
    h.run_steps(8);
    let at = places(&h);
    for press in ["Tick none", "Tick all", "One file per toolpath", "Tick none", "One file per toolpath", "Tick all"] {
        h.get_by_label(press).click();
        h.run_steps(6);
        assert_eq!(places(&h), at, "after {press}");
    }
    h.get_by_label("One file per toolpath").click();
    h.run_steps(3);
    assert_eq!(inside(&h), ["Corner", "Trough", "Lettering", "Gingerbread"]);
    for (f, n) in planned(&h) {
        assert!(f.contains(&n), "{f}");
    }
    h.get_by_label("One file per toolpath").click();
    h.get_by_label("Tick none").click();
    h.run_steps(3);
    assert!(planned(&h).is_empty() && h.query_by_label("No file: tick a toolpath").is_some());
    h.get_by_label("Export").click();
    h.run_steps(3);
    assert!(h.state().export.is_some(), "nothing to write: the window stays");
    // the air cut and the ghost run follow the same ticks
    h.state_mut().export = None;
    command(&mut h, "aircut");
    assert_eq!(inside(&h), ["Corner"]);
    // everything switched off: no file, and no silent whole job either
    h.state_mut().export = None;
    command(&mut h, "ops:hideall");
    command(&mut h, "export");
    assert!(planned(&h).is_empty());
}

#[test]
fn one_toolpath_or_one_folder_exports_alone_and_no_file_writes_over_another() {
    let mut h = cutting_board();
    h.state_mut().canvas.doc.ops[1].visible = false;
    let link = h.get_by_label("+ New folder").rect();
    let mut seen: Vec<String> = Vec::new();
    for (k, n) in ["Corner", "Trough", "Lettering", "Gingerbread"].into_iter().enumerate() {
        mouse(&mut h, egui::pos2(link.left() + 60.0, link.top() - 6.0 - 36.0 * (4 - k) as f32 + 18.0), egui::PointerButton::Secondary);
        h.get_by_label("Export Only This Toolpath…").click();
        h.run_steps(5);
        assert_eq!(inside(&h), [n], "asked for by name: in, also when its eye is off");
        seen.extend(planned(&h).into_iter().map(|p| p.0));
        // the setup sheet is about this file only (it listed the whole job)
        let a = h.state();
        let d = a.export.as_ref().unwrap();
        let html = a.setup_sheet(0.0, &d.names, &d.pick, &a.export_name(d)).unwrap();
        for other in ["Corner", "Trough", "Lettering", "Gingerbread"].into_iter().filter(|o| *o != n) {
            assert!(!html.contains(other), "{n}: the sheet lists {other}");
        }
        h.state_mut().export = None;
        h.run_steps(2);
    }
    for f in ["A", "B"] {
        let at = if f == "A" { 0 } else { 2 };
        h.state_mut().test_op_folder(at, f);
        command(&mut h, &format!("exportgroup:{f}"));
        assert_eq!(planned(&h).len(), 1);
        seen.extend(planned(&h).into_iter().map(|p| p.0));
        h.state_mut().export = None;
    }
    // a folder with one switched off: without it; wholly switched off: asked for all the same
    for (off, want) in [(vec![1], vec!["Corner"]), (vec![0, 1], vec!["Corner, Trough"])] {
        for i in 0..2 {
            h.state_mut().test_op_folder(i, "Both");
            h.state_mut().canvas.doc.ops[i].visible = !off.contains(&i);
        }
        command(&mut h, "exportgroup:Both");
        assert_eq!(inside(&h), want);
        h.state_mut().export = None;
    }
    h.state_mut().canvas.doc.ops[0].visible = true;
    command(&mut h, "export");
    seen.extend(planned(&h).into_iter().map(|p| p.0));
    let n = seen.len();
    seen.sort();
    seen.dedup();
    assert_eq!(seen.len(), n, "{seen:?}");
}

/// Send to Control, Jobs: nobody ticks a list there, the eyes decide, and what is left out is said.
#[test]
fn a_toolpath_switched_off_never_reaches_the_machine_by_another_way() {
    let mut h = cutting_board();
    let mut doc = h.state_mut().canvas.doc.clone();
    doc.ops[1].visible = false;
    let gen = pipeline::regenerate(&doc);
    let r = crate::control::prepare(&doc, Some(&gen), "board").unwrap();
    assert!(!r.files.iter().any(|f| f.text.contains("Trough")) && r.files[0].text.contains("Corner"));
    assert_eq!(r.left_out, ["Trough"]);
    let dir = std::env::temp_dir().join(format!("gcarve-left-out-{}", std::process::id()));
    let said = crate::jobs::export_to_dir(&doc, "board", &dir, &UserPosts::load()).unwrap();
    assert!(said.contains("Trough"), "{said}");
    let all: String = std::fs::read_dir(&dir).unwrap().flatten().filter_map(|e| std::fs::read_to_string(e.path()).ok()).collect();
    std::fs::remove_dir_all(&dir).unwrap();
    assert!(all.contains("Corner") && !all.contains("Trough"));
    doc.ops.iter_mut().for_each(|o| o.visible = false);
    assert!(crate::control::prepare(&doc, Some(&gen), "board").err().unwrap().contains("switched off"));
}

/// Ticket #526: opening a finished toolpath, and Cancel without a change, worked every toolpath out again.
#[test]
fn a_toolpath_form_that_changes_nothing_works_nothing_out_again() {
    for (mm, simulate) in [(false, false), (false, true), (true, true)] {
        let mut h = app();
        h.state_mut().test_open("showcase.tlp", include_bytes!("../../../samples/showcase.tlp"));
        h.run_steps(4);
        // and a 3D toolpath with two roughing bits and depths that don't come out even in the form
        let a = h.state_mut();
        let r = gcarve_core::document::Relief { id: 1, name: "m".into(), x: 1.0, y: 1.0, w: 3.0, h: 2.0, depth: 0.3, nx: 3, ny: 3, height: vec![0.0, 1.0, 0.0, 1.0, 0.5, 1.0, 0.0, 1.0, 0.0], ..Default::default() };
        a.canvas.doc.reliefs.push(r);
        a.canvas.doc.ops.push(Op { name: "3D".into(), kind: OpType::Relief, relief: 1, tool: 1, clear_tool: 0, clear_more: vec![1], clear_down: vec![0.0333333], rough: true, rough_stepdown: 0.1234567, stepover: 0.333, rough_stepover: 0.4321, finish_down: 0.0987654, ..Default::default() });
        a.canvas.mutated();
        h.run_steps(4);
        if mm {
            h.state_mut().test_push("units:mm");
        }
        h.state_mut().test_push(if simulate { "mode:Simulate" } else { "mode:Design" });
        for _ in 0..400 {
            h.run_steps(1);
        }
        assert_eq!((h.state().simulating(), h.state().player.rev == h.state().canvas.rev), (simulate, simulate));
        let n = h.state().canvas.doc.ops.len();
        for i in 0..n {
            // picking a row works its preview out once
            h.state_mut().shell.op_sel = Some(i);
            for _ in 0..60 {
                h.run_steps(1);
            }
            let was = (h.state().canvas.gen_seq, h.state().canvas.rev, h.state().canvas.doc.ops.clone());
            for button in ["Cancel", "OK"] {
                h.state_mut().shell.push(format!("opedit:{i}"));
                for _ in 0..40 {
                    h.run_steps(1);
                }
                assert!(h.state().cam.op.is_some());
                let a = h.state();
                assert_eq!(a.canvas.gen_seq, was.0, "{}: opened, mm {mm}, simulate {simulate}", was.2[i].name);
                h.get_by_label(button).click();
                for _ in 0..40 {
                    h.run_steps(1);
                }
                let a = h.state();
                assert!(a.cam.op.is_none());
                assert_eq!((a.canvas.gen_seq, a.canvas.rev), (was.0, was.1), "{}: {button}, mm {mm}, simulate {simulate}", was.2[i].name);
                assert!(a.canvas.doc.ops == was.2, "{button} changed {}", was.2[i].name);
            }
        }
        // a real change is worked out, and Cancel takes it back
        h.state_mut().shell.push(format!("opedit:{}", n - 1));
        h.run_steps(4);
        let was = h.state().canvas.gen_seq;
        h.state_mut().cam.op.as_mut().unwrap().op.climb ^= true;
        for _ in 0..60 {
            h.run_steps(1);
        }
        assert!(h.state().canvas.gen_seq > was, "a change shows");
        let was = h.state().canvas.gen_seq;
        h.get_by_label("Cancel").click();
        for _ in 0..60 {
            h.run_steps(1);
        }
        assert!(h.state().canvas.gen_seq > was, "Cancel shows the old one again");
    }
}

/// File › Setup Sheet… names the files as the export window does, and Save Preview Image shows only what is cut.
#[test]
fn switched_off_toolpaths_are_not_in_the_preview_and_the_setup_sheet_names_the_part() {
    let mut h = app();
    let a = h.state_mut();
    let ids: Vec<i32> = (0..2).map(|k| a.canvas.doc.add(make_rect(k as f64 * 5.0 + 1.0, 1.0, k as f64 * 5.0 + 4.0, 4.0), None)).collect();
    a.canvas.doc.ops = vec![profile("Left", &[ids[0]]), profile("Right", &[ids[1]])];
    a.name = "job".into();
    a.canvas.mutated();
    a.full_gen();
    let png = |a: &App| crate::setupsheet::preview_png(&a.canvas.doc, a.gen.as_ref().unwrap(), 50_000);
    let both = png(a).unwrap();
    assert!(!a.shown_setup_sheet().unwrap().contains("job_Left"));
    a.canvas.doc.ops[1].visible = false;
    assert_ne!(png(a).unwrap(), both);
    assert!(a.shown_setup_sheet().unwrap().contains("job_Left"));
    a.canvas.doc.ops[0].visible = false;
    assert!(png(a).is_none());
}

/// How long Simulate takes to get ready: `GCARVE_SIM_IN=x.tlp cargo test --release -p gcarve-app sim_ready_time -- --ignored --nocapture`
#[test]
#[ignore]
fn sim_ready_time() {
    let Ok(f) = std::env::var("GCARVE_SIM_IN") else { return };
    let mut h = app();
    h.state_mut().test_open("x.tlp", &std::fs::read(f).unwrap());
    h.run_steps(4);
    h.state_mut().full_gen();
    h.state_mut().test_push("mode:Simulate");
    let (t, mut frames, mut slowest) = (std::time::Instant::now(), 0, 0.0f64);
    while !h.state().player.ready() || h.state().player.rev != h.state().canvas.rev {
        let f = std::time::Instant::now();
        h.run_steps(1);
        slowest = slowest.max(f.elapsed().as_secs_f64());
        frames += 1;
        assert!(frames < 100_000);
    }
    println!("ready after {:.2} s of work in {frames} frames, the slowest {:.0} ms", t.elapsed().as_secs_f64(), slowest * 1000.0);
    let p = &h.state().player;
    println!("deepest {:.4}, sum {:.6}", p.hf.depth.iter().cloned().fold(0.0, f32::max), p.hf.depth.iter().map(|d| *d as f64).sum::<f64>());
    let p = &mut h.state_mut().player;
    p.reset();
    let (n, r) = (p.segs.len(), p.hf.res);
    let t = std::time::Instant::now();
    p.advance(p.total);
    println!("carving alone {:.2} s, {n} moves, {} x {} cells of {r:.4} in, sum {:.6}", t.elapsed().as_secs_f64(), p.hf.nx, p.hf.ny, p.hf.depth.iter().map(|d| *d as f64).sum::<f64>());
}

/// Simulate gets ready in slices without a picture in between: the end is the same as carving everything at once.
#[test]
fn the_prepared_simulation_is_the_whole_carving_and_its_picture() {
    let mut h = app();
    h.state_mut().test_open("showcase.tlp", include_bytes!("../../../samples/showcase.tlp"));
    h.run_steps(4);
    h.state_mut().test_push("mode:Simulate");
    let mut n = 0;
    while !h.state().player.ready() {
        h.run_steps(1);
        n += 1;
        assert!(n < 3000);
    }
    let p = &mut h.state_mut().player;
    assert_eq!(p.pos, p.total);
    let (depth, picture) = (p.hf.depth.clone(), p.rgba.clone());
    let (mut hf, mut rgba) = (p.hf.clone(), Vec::new());
    p.reset();
    assert!(p.rgba != picture);
    p.advance(p.total);
    assert!(p.hf.depth == depth, "the same carving");
    hf.depth = depth;
    gcarve_core::sim::shade_into(&hf, &p.material, &mut rgba, gcarve_core::sim::CellRect { ix0: 0, iy0: 0, ix1: hf.nx - 1, iy1: hf.ny - 1 });
    let off = rgba.chunks(4).zip(picture.chunks(4)).filter(|(a, b)| a != b && (a[3], b[3]) != (0, 0)).count(); // (a hole keeps the colour under it)
    assert_eq!((off, rgba.len()), (0, picture.len()), "the picture shows all of it");
}

/// Review of 2026-12-30: Dock › Quit, a log out or a restart ends the Mac app without its question, and the end of the
/// program then threw the safety copy away as well.
#[test]
fn an_unsaved_drawing_keeps_its_safety_copy_when_the_program_ends_without_asking() {
    crate::ui_e2e::sandbox();
    let mut h: egui_kittest::Harness<'static, App> = egui_kittest::Harness::builder().with_max_steps(200).build_eframe(|cc| App::new(cc));
    let a = h.state_mut();
    a.canvas.dirty = false;
    assert!(!a.keeps_safety_copy(), "nothing unsaved: the copy goes");
    a.canvas.dirty = true;
    assert!(a.keeps_safety_copy());
}
