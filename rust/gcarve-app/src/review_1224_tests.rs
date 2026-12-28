//! One account project open on two computers, in two tabs, offline: no save writes over another without being asked
//! (server/versions.go, gcarve-ui conflict.rs).
use super::*;
use std::io::{Read, Write};
use std::sync::{Arc, Mutex};

type H = egui_kittest::Harness<'static, App>;

/// the server's rules in small: id → (name, contents, rev); and what was asked of it
#[derive(Default)]
struct Shelf {
    docs: Vec<(String, String, String, i64)>,
    log: Vec<String>,
    slow_ms: u64,
}

fn server() -> (String, Arc<Mutex<Shelf>>) {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", l.local_addr().unwrap());
    let shelf = Arc::new(Mutex::new(Shelf::default()));
    let s2 = shelf.clone();
    std::thread::spawn(move || {
        for c in l.incoming().flatten() {
            let s = s2.clone();
            std::thread::spawn(move || answer(c, &s));
        }
    });
    (url, shelf)
}

fn answer(mut c: std::net::TcpStream, s: &Mutex<Shelf>) {
    let (mut buf, mut b) = (Vec::new(), [0u8; 65536]);
    let (head, body) = loop {
        let Ok(n) = c.read(&mut b) else { return };
        if n == 0 {
            return;
        }
        buf.extend_from_slice(&b[..n]);
        if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            let head = String::from_utf8_lossy(&buf[..i]).to_string();
            let len = head.lines().find_map(|l| l.to_lowercase().strip_prefix("content-length: ").and_then(|v| v.trim().parse::<usize>().ok())).unwrap_or(0);
            if buf.len() >= i + 4 + len {
                break (head, buf[i + 4..i + 4 + len].to_vec());
            }
        }
    };
    let mut w = head.split_whitespace();
    let (method, path) = (w.next().unwrap_or("").to_string(), w.next().unwrap_or("").to_string());
    let j: serde_json::Value = serde_json::from_slice(&body).unwrap_or_default();
    let slow = s.lock().unwrap().slow_ms;
    if method != "GET" {
        std::thread::sleep(std::time::Duration::from_millis(slow));
    }
    let mut g = s.lock().unwrap();
    let text = |k: &str| j[k].as_str().unwrap_or("").to_string();
    let one = |d: &(String, String, String, i64)| serde_json::json!({"id": d.0, "name": d.1, "data": d.2, "rev": d.3, "updated": 1_798_000_000});
    let id = path.strip_prefix("/api/projects/").unwrap_or("").to_string();
    let (code, out) = if path == "/api/projects" && method == "POST" {
        let d = (format!("id{}", g.docs.len() + 1), text("name"), text("data"), 1);
        g.log.push(format!("POST {} of={} base={}", d.1, text("copy_of"), j["base"]));
        g.docs.push(d.clone());
        (201, one(&d))
    } else if path == "/api/projects" {
        (200, serde_json::json!({"projects": g.docs.iter().map(one).collect::<Vec<_>>()}))
    } else if id.is_empty() {
        (200, serde_json::json!({}))
    } else if let Some(k) = g.docs.iter().position(|d| d.0 == id) {
        if method == "PUT" {
            g.log.push(format!("PUT {id} base={} replace={}", j["base"], j["replace"]));
            if j["base"].as_i64().is_some_and(|b| b != g.docs[k].3) && g.docs[k].2 != text("data") {
                (409, serde_json::json!({"stale": true, "rev": g.docs[k].3, "updated": 1_798_000_000, "error": "newer"}))
            } else {
                g.docs[k].2 = text("data");
                g.docs[k].3 += 1;
                (200, one(&g.docs[k]))
            }
        } else {
            (200, one(&g.docs[k]))
        }
    } else {
        (404, serde_json::json!({"error": "project not found"}))
    };
    drop(g);
    let out = out.to_string();
    let _ = write!(c, "HTTP/1.1 {code} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{out}", out.len());
}

fn app() -> H {
    crate::ui_e2e::sandbox();
    let mut h: H = egui_kittest::Harness::builder().with_size(egui::vec2(1400.0, 900.0)).with_max_steps(400).build_eframe(|cc| App::new(cc));
    h.run_steps(4);
    h
}
/// a drawing whose one rectangle stands at `x`: tells whose version is whose
fn draw(h: &mut H, x: f64) {
    let c = &mut h.state_mut().canvas;
    c.doc.shapes.clear();
    c.doc.add(gcarve_core::geom::make_rect(x, 1.0, x + 2.0, 3.0), None);
    c.mutated();
    c.dirty = true;
}
fn at(json: &str) -> f64 {
    let d = project::load_project(json).unwrap();
    d.shapes[0].c.nodes.iter().map(|n| n.p.x).fold(f64::MAX, f64::min)
}
fn save(h: &mut H) {
    let ctx = h.ctx.clone();
    h.state_mut().test_save_online(&ctx);
}
fn until(h: &mut H, what: &str, f: impl Fn(&App) -> bool) {
    let t = std::time::Instant::now();
    while !f(h.state()) {
        assert!(t.elapsed().as_secs() < 15, "{what}: {:?} {}", h.state().test_account_state(), h.state().message);
        h.run_steps(1);
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    h.run_steps(3);
}
fn saved(h: &mut H, rev: i64) {
    until(h, "saved", |a| a.test_account_state() == (rev, false, 0, 0));
}
fn asked(h: &mut H) {
    until(h, "asked", |a| a.test_account_state().2 == 1);
    assert!(h.state().test_account_state().1, "still unsaved");
}
fn press(h: &mut H, label: &str) {
    use egui_kittest::kittest::Queryable;
    h.get_by_role_and_label(egui::accesskit::Role::Button, label).click();
    h.run_steps(3);
}

/// "Sign", version 1, open on two computers; the first one has saved version 2 (its rectangle at 10)
fn two_computers() -> (H, H, Arc<Mutex<Shelf>>, String) {
    let (url, shelf) = server();
    let mut one = app();
    draw(&mut one, 1.0);
    shelf.lock().unwrap().docs.push(("id1".into(), "Sign".into(), project::save_project(&one.state().canvas.doc), 1));
    let mut two = app();
    for h in [&mut one, &mut two] {
        h.state_mut().test_from_account(&url, "id1", "Sign", 1);
    }
    draw(&mut one, 10.0);
    save(&mut one);
    saved(&mut one, 2);
    draw(&mut two, 20.0);
    save(&mut two);
    asked(&mut two);
    assert_eq!(at(&shelf.lock().unwrap().docs[0].2), 10.0, "nothing was written over");
    (one, two, shelf, url)
}

#[test]
fn keep_both_saves_mine_as_a_copy() {
    let (mut one, mut two, shelf, _) = two_computers();
    two.key_press(egui::Key::Enter); // = Keep both
    two.run_steps(3);
    saved(&mut two, 1);
    {
        let s = shelf.lock().unwrap();
        assert!(at(&s.docs[0].2) == 10.0 && s.docs[1].1 == "Sign (2)" && at(&s.docs[1].2) == 20.0);
        assert!(s.log.iter().any(|l| l == "POST Sign (2) of=id1 base=1"), "{:?}", s.log);
    }
    // each goes on with its own
    assert_eq!(two.state().test_ids().4, "id2");
    draw(&mut two, 21.0);
    save(&mut two);
    saved(&mut two, 2);
    draw(&mut one, 11.0);
    save(&mut one);
    saved(&mut one, 3);
    let s = shelf.lock().unwrap();
    assert_eq!((at(&s.docs[0].2), at(&s.docs[1].2)), (11.0, 21.0));
}

#[test]
fn replace_and_use_that_one_do_what_they_say() {
    let (mut one, mut two, shelf, _) = two_computers();
    press(&mut two, "Replace it");
    saved(&mut two, 3);
    assert_eq!(at(&shelf.lock().unwrap().docs[0].2), 20.0);
    assert!(shelf.lock().unwrap().log.iter().any(|l| l == "PUT id1 base=2 replace=true"));
    // now the first computer is the one behind; it takes the stored one, in the same tab
    draw(&mut one, 12.0);
    save(&mut one);
    asked(&mut one);
    let tabs = one.state().tabs.len();
    press(&mut one, "Use that one");
    until(&mut one, "opened", |a| a.test_account_state() == (3, false, 0, 0));
    assert_eq!(one.state().tabs.len(), tabs);
    assert_eq!(at(&project::save_project(&one.state().canvas.doc)), 20.0);
    draw(&mut one, 13.0);
    save(&mut one);
    saved(&mut one, 4);
}

#[test]
fn closed_without_an_answer_it_stays_unsaved_and_asks_again() {
    let (_, mut two, shelf, _) = two_computers();
    two.key_press(egui::Key::Escape);
    two.run_steps(3);
    assert_eq!(two.state().test_account_state(), (1, true, 0, 0));
    save(&mut two);
    asked(&mut two);
    assert_eq!(at(&shelf.lock().unwrap().docs[0].2), 10.0);
    // a quit waits for the answer
    two.input_mut().viewports.entry(egui::ViewportId::ROOT).or_default().events.push(egui::ViewportEvent::Close);
    two.run_steps(3);
    assert_eq!(two.state().test_account_state().2, 1);
}

#[test]
fn save_pressed_twice_is_no_conflict_with_oneself() {
    let (url, shelf) = server();
    let mut h = app();
    draw(&mut h, 1.0);
    shelf.lock().unwrap().docs.push(("id1".into(), "Sign".into(), project::save_project(&h.state().canvas.doc), 1));
    shelf.lock().unwrap().slow_ms = 300;
    h.state_mut().test_from_account(&url, "id1", "Sign", 1);
    draw(&mut h, 2.0);
    save(&mut h);
    h.run_steps(2);
    draw(&mut h, 3.0);
    save(&mut h);
    save(&mut h);
    until(&mut h, "both saved", |a| a.test_account_state() == (3, false, 0, 0));
    let s = shelf.lock().unwrap();
    assert!(at(&s.docs[0].2) == 3.0 && s.log == ["PUT id1 base=1 replace=null", "PUT id1 base=2 replace=null"], "{:?}", s.log);
}

#[test]
fn the_same_project_in_two_tabs_and_after_an_hour_offline() {
    let (url, shelf) = server();
    let mut h = app();
    draw(&mut h, 1.0);
    shelf.lock().unwrap().docs.push(("id1".into(), "Sign".into(), project::save_project(&h.state().canvas.doc), 1));
    h.state_mut().test_from_account(&url, "id1", "Sign", 1);
    h.state_mut().test_new_tab();
    h.state_mut().test_from_account(&url, "id1", "Sign", 1);
    draw(&mut h, 5.0);
    save(&mut h);
    saved(&mut h, 2);
    h.state_mut().test_tab(0);
    // no connection: said, still unsaved, nothing lost
    h.state_mut().cloud.base = "http://127.0.0.1:9".into();
    draw(&mut h, 6.0);
    save(&mut h);
    until(&mut h, "offline", |a| a.test_account_state() == (1, true, 0, 0) && !a.cloud.saving());
    h.state_mut().cloud.base = url;
    save(&mut h);
    asked(&mut h);
    // answered from the other tab: the right drawing is saved
    h.state_mut().test_tab(1);
    h.run_steps(2);
    press(&mut h, "Keep both");
    until(&mut h, "copy", |a| a.test_ids().4 == "id2" && !a.test_account_state().1);
    let s = shelf.lock().unwrap();
    assert_eq!((at(&s.docs[0].2), at(&s.docs[1].2)), (5.0, 6.0));
}

#[test]
fn deleted_on_the_other_computer_it_can_be_saved_again() {
    let (url, shelf) = server();
    let mut h = app();
    h.state_mut().test_from_account(&url, "gone", "Sign", 4);
    draw(&mut h, 7.0);
    save(&mut h);
    asked(&mut h);
    press(&mut h, "Save it again");
    saved(&mut h, 1);
    let s = shelf.lock().unwrap();
    assert!(s.docs.len() == 1 && s.docs[0].1 == "Sign" && at(&s.docs[0].2) == 7.0);
}

/// "Sign" (its rectangle at 1) open from the account, version 1
fn from_account(slow_ms: u64) -> (H, Arc<Mutex<Shelf>>) {
    let (url, shelf) = server();
    let mut h = app();
    draw(&mut h, 1.0);
    shelf.lock().unwrap().docs.push(("id1".into(), "Sign".into(), project::save_project(&h.state().canvas.doc), 1));
    shelf.lock().unwrap().slow_ms = slow_ms;
    h.state_mut().test_from_account(&url, "id1", "Sign", 1);
    (h, shelf)
}
fn save_as(h: &mut H, doc: u64, path: &str) {
    let (ctx, rev) = (h.ctx.clone(), h.state().canvas.rev);
    h.state_mut().saved_as(doc, rev, Some(path.into()), &ctx);
}
/// Save to Cloud on the copy: nothing may reach the project it was copied from; the person is asked where it goes
fn asks_where(h: &mut H, shelf: &Mutex<Shelf>, holds: f64) {
    let sent = shelf.lock().unwrap().log.len();
    draw(h, 50.0);
    save(h);
    let t = std::time::Instant::now();
    while t.elapsed().as_millis() < 400 {
        h.run_steps(1);
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let s = shelf.lock().unwrap();
    assert_eq!((at(&s.docs[0].2), s.log.len()), (holds, sent), "the original was written over: {:?}", s.log);
    assert!(h.state().projects.open && h.state().test_ids().4.is_empty());
}

#[test]
fn a_save_as_copy_never_goes_into_the_original_cloud_project() {
    // opened from the account, then Save As under another name
    let (mut h, shelf) = from_account(0);
    let doc = h.state().test_ids().0;
    save_as(&mut h, doc, "/x/Sign test.tlp");
    asks_where(&mut h, &shelf, 1.0);
    // a file on this computer that is in the account too, then Save As, the same name in another folder included
    let (mut h, shelf) = from_account(0);
    let doc = h.state().test_ids().0;
    h.state_mut().test_file("Sign", Some("/x/Sign.tlp"));
    save_as(&mut h, doc, "/y/Sign.tlp");
    asks_where(&mut h, &shelf, 1.0);
    // answered while another tab is open
    let (mut h, shelf) = from_account(0);
    let doc = h.state().test_ids().0;
    h.state_mut().test_new_tab();
    save_as(&mut h, doc, "/x/Sign test.tlp");
    h.state_mut().test_tab(0);
    asks_where(&mut h, &shelf, 1.0);
}

#[test]
fn the_first_file_of_a_cloud_project_and_a_plain_save_keep_its_place_in_the_account() {
    let (mut h, shelf) = from_account(0);
    let doc = h.state().test_ids().0;
    save_as(&mut h, doc, "/x/Sign.tlp"); // Save on a drawing from the account asks for a file: the same project
    save_as(&mut h, doc, "/x/Sign.tlp"); // Save As over its own file
    draw(&mut h, 5.0);
    save(&mut h);
    saved(&mut h, 2);
    assert_eq!(at(&shelf.lock().unwrap().docs[0].2), 5.0);
}

#[test]
fn a_cloud_save_answered_after_save_as_does_not_tie_the_copy_to_the_original() {
    let (mut h, shelf) = from_account(300);
    let doc = h.state().test_ids().0;
    draw(&mut h, 2.0);
    save(&mut h);
    save_as(&mut h, doc, "/x/Sign test.tlp");
    until(&mut h, "answered", |a| a.test_account_state().3 == 0 && !a.cloud.saving());
    assert_eq!((h.state().test_ids().2.as_str(), at(&shelf.lock().unwrap().docs[0].2)), ("Sign test", 2.0));
    asks_where(&mut h, &shelf, 2.0);
    // refused instead (newer in the account): the question was about the original, not about the copy
    let (mut h, shelf) = from_account(300);
    shelf.lock().unwrap().docs[0].3 = 7;
    draw(&mut h, 2.0);
    save(&mut h);
    save_as(&mut h, doc, "/x/Sign test.tlp");
    until(&mut h, "refused", |a| a.test_account_state().3 == 0 && !a.cloud.saving());
    assert_eq!(h.state().test_account_state().2, 0);
    asks_where(&mut h, &shelf, 1.0);
    // the question was open already
    let (_, mut two, shelf, _) = two_computers();
    let doc = two.state().test_ids().0;
    save_as(&mut two, doc, "/x/Sign test.tlp");
    two.run_steps(3);
    assert_eq!(two.state().test_account_state().2, 0);
    asks_where(&mut two, &shelf, 10.0);
}

#[test]
fn an_assistants_save_under_a_new_name_is_a_copy_too() {
    use crate::mcp::McpApp;
    let (mut h, shelf) = from_account(0);
    let dir = std::env::temp_dir().join(format!("gcarve-copy-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let to = dir.join("Sign test.tlp");
    McpHost(h.state_mut()).save(to.to_str()).unwrap();
    assert_eq!(h.state().test_ids().2, "Sign test");
    asks_where(&mut h, &shelf, 1.0);
    let _ = std::fs::remove_dir_all(dir);
}
