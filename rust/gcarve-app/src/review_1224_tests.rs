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
    /// the account's bits and their number (None: a server from before the numbers); the bits another computer saves the
    /// moment this one's next upload arrives, and how many more times it does so
    bits: serde_json::Value,
    bits_rev: Option<i64>,
    other: Option<(serde_json::Value, u32)>,
    /// a project that is refused for want of room; what waits in Shared with Me
    full: String,
    shares: Vec<(i64, String)>,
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
    let base = path.split("?base=").nth(1).and_then(|b| b.parse::<i64>().ok());
    let share = path.strip_prefix("/api/shares/").and_then(|p| p.split(['/', '?']).next()).and_then(|i| i.parse::<i64>().ok());
    let (code, out) = if let Some(i) = share {
        g.log.push(format!("{method} share {i}"));
        let data = g.shares.iter().find(|s| s.0 == i).map(|s| s.1.clone());
        if method == "DELETE" {
            g.shares.retain(|s| s.0 != i);
        }
        data.map_or((404, serde_json::json!({"error": "gone"})), |d| (200, serde_json::json!({"kind": "project", "name": format!("Share {i}"), "data": if method == "DELETE" { String::new() } else { d }})))
    } else if method == "PUT" && !g.full.is_empty() && path.ends_with(&g.full) {
        (413, serde_json::json!({"error": "Your storage is full"}))
    } else if path == "/api/account/library" {
        (200, serde_json::json!({"bits": g.bits, "bitsRev": g.bits_rev, "machines": null, "machinesRev": g.bits_rev.map(|_| 0), "bitsUnbased": g.bits_rev.map(|_| 0), "machinesUnbased": g.bits_rev.map(|_| 0)}))
    } else if path.starts_with("/api/account/library/bits") {
        if let Some((list, n)) = g.other.take() {
            g.bits = list.clone();
            g.bits_rev = g.bits_rev.map(|r| r + 1);
            g.other = (n > 1).then_some((list, n - 1));
        }
        g.log.push(format!("bits base={base:?}"));
        match (base, g.bits_rev) {
            (Some(b), Some(r)) if b != r && g.bits != j => (409, serde_json::json!({"stale": true, "rev": r, "data": g.bits, "unbased": 0, "error": "newer"})),
            (_, r) => {
                g.bits_rev = r.map(|r| r + i64::from(g.bits != j));
                g.bits = j.clone();
                (200, serde_json::json!({"ok": true, "rev": g.bits_rev}))
            }
        }
    } else if path.starts_with("/api/account/library/") {
        (200, serde_json::json!({"ok": true, "rev": g.bits_rev.map(|_| 0)}))
    } else if path == "/api/projects" && method == "POST" {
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

/// Two computers, one bit library (L2 of the review of 2026-12-30): the whole list went up over what the other had added.
#[test]
fn a_bit_added_on_another_computer_meanwhile_is_kept() {
    use gcarve_core::document::Tool;
    let list = |l: &[(&str, f64)]| crate::library::bits_json(&l.iter().map(|(n, f)| Tool { name: (*n).into(), feed_xy: *f, ..Default::default() }).collect::<Vec<_>>());
    let names = |v: &serde_json::Value| crate::library::bits_from(v).iter().map(|t| t.name.clone()).collect::<Vec<_>>();
    let mine = || names(&crate::library::local("bits"));
    let (url, shelf) = server();
    {
        let mut s = shelf.lock().unwrap();
        (s.bits, s.bits_rev) = (list(&[("A", 10.0), ("B", 20.0)]), Some(7));
    }
    crate::store::in_memory();
    let mut h = app();
    crate::toollib::store(&[Tool { name: "Here".into(), ..Default::default() }]);
    h.state_mut().test_from_account(&url, "id1", "Sign", 1);
    let ctx = h.ctx.clone();
    h.state_mut().cloud.fetch_library(&ctx);
    let quiet = |h: &mut H| {
        until(h, "quiet", |a| a.cloud.busy == 0 && a.lib_ready && a.lib_sync.iter().all(|s| !s.0 && !s.1));
        h.run_steps(5);
    };
    quiet(&mut h);
    assert_eq!((names(&shelf.lock().unwrap().bits), mine()), (vec!["A".to_string(), "B".into(), "Here".into()], vec!["A".to_string(), "B".into(), "Here".into()]));
    let sends = |s: &Mutex<Shelf>| s.lock().unwrap().log.iter().filter(|l| l.starts_with("bits")).count();
    let n = sends(&shelf);
    h.run_steps(20);
    assert_eq!(sends(&shelf), n, "nothing changed, nothing goes up");
    // here B is deleted and F added; the other computer has just added E
    shelf.lock().unwrap().other = Some((list(&[("A", 10.0), ("B", 20.0), ("Here", 0.0), ("E", 50.0)]), 1));
    let mut l = crate::toollib::load();
    l.retain(|t| t.name != "B");
    l.push(Tool { name: "F".into(), ..Default::default() });
    crate::toollib::save(&l);
    h.run_steps(2);
    quiet(&mut h);
    assert_eq!(names(&shelf.lock().unwrap().bits), ["A", "Here", "E", "F"]);
    assert_eq!(mine(), ["A", "Here", "E", "F"]);
    assert!(shelf.lock().unwrap().log.ends_with(&["bits base=Some(8)".to_string(), "bits base=Some(9)".into()]), "{:?}", shelf.lock().unwrap().log);
    // a computer that writes every time doesn't keep this one sending for ever
    shelf.lock().unwrap().other = Some((list(&[("Z", 1.0)]), 1000));
    l.push(Tool { name: "G".into(), ..Default::default() });
    crate::toollib::save(&l);
    let n = sends(&shelf);
    h.run_steps(2);
    quiet(&mut h);
    assert!(sends(&shelf) - n <= 7, "{}", sends(&shelf) - n);
    assert!(mine().contains(&"G".to_string()) && mine().contains(&"Z".to_string()));
    // a server from before the numbers: as it always was
    {
        let mut s = shelf.lock().unwrap();
        (s.other, s.bits, s.bits_rev) = (None, list(&[("Old", 1.0)]), None);
    }
    h.state_mut().cloud.fetch_library(&ctx);
    h.run_steps(2);
    quiet(&mut h);
    assert!(names(&shelf.lock().unwrap().bits).contains(&"Old".to_string()) && shelf.lock().unwrap().log.last().unwrap() == "bits base=None");
}

// ---- review of 2026-12-30, second part ----

/// One project in two tabs, both saved while the first upload runs: the second was refused without a word, and its tab
/// was marked saved by the first one's answer.
#[test]
fn two_tabs_of_one_project_saved_at_once_lose_nothing() {
    let (url, shelf) = server();
    let mut h = app();
    draw(&mut h, 1.0);
    let json = project::save_project(&h.state().canvas.doc);
    shelf.lock().unwrap().docs.push(("id1".into(), "Sign".into(), json, 1));
    h.state_mut().test_from_account(&url, "id1", "Sign", 1);
    draw(&mut h, 5.0);
    h.state_mut().new_tab();
    h.run_steps(2);
    h.state_mut().test_from_account(&url, "id1", "Sign", 1);
    draw(&mut h, 6.0);
    shelf.lock().unwrap().slow_ms = 300;
    h.state_mut().test_tab(0);
    save(&mut h);
    h.state_mut().test_tab(1);
    save(&mut h);
    until(&mut h, "both answered", |a| a.cloud.busy == 0 && a.cloud_saving.is_empty() && a.cloud_wait.is_empty());
    assert_eq!(at(&shelf.lock().unwrap().docs[0].2), 5.0, "the first one is stored");
    let a = h.state();
    assert!(a.canvas.dirty && a.refused.len() == 1, "the second is unsaved and asked about: {} {}", a.canvas.dirty, a.refused.len());
    h.state_mut().test_tab(0);
    assert_eq!((h.state().cloud_rev, h.state().canvas.dirty), (2, false));
}

/// A save that failed while another one worked was never mentioned.
#[test]
fn a_failed_save_is_named_although_another_one_worked() {
    let (url, shelf) = server();
    let mut h = app();
    draw(&mut h, 1.0);
    let json = project::save_project(&h.state().canvas.doc);
    shelf.lock().unwrap().docs.extend([("id1".to_string(), "Full".to_string(), json.clone(), 1), ("id2".into(), "Fine".into(), json, 1)]);
    shelf.lock().unwrap().full = "id1".into();
    h.state_mut().test_from_account(&url, "id1", "Full", 1);
    draw(&mut h, 5.0);
    shelf.lock().unwrap().slow_ms = 300;
    save(&mut h);
    h.state_mut().new_tab();
    h.run_steps(2);
    h.state_mut().test_from_account(&url, "id2", "Fine", 1);
    draw(&mut h, 6.0);
    shelf.lock().unwrap().slow_ms = 300;
    save(&mut h);
    until(&mut h, "both answered", |a| a.cloud.busy == 0 && a.cloud_saving.is_empty());
    assert!(h.state().message.contains("Full"), "{}", h.state().message);
}

/// A quit that stopped at the Save As window: the next one threw away the drawing discarded in the first.
#[test]
fn a_quit_that_stopped_forgets_its_discards() {
    let mut h = app();
    let ctx = h.ctx.clone();
    draw(&mut h, 1.0);
    h.state_mut().resolve(Pending::Quit, &ctx, false);
    h.state_mut().new_tab();
    draw(&mut h, 2.0);
    let (doc, rev) = (h.state().doc_id, h.state().canvas.rev);
    h.state_mut().after_save = Some((doc, Pending::Quit));
    h.state_mut().saved_as(doc, rev, None, &ctx);
    h.run_steps(6);
    assert_eq!(h.state().quit_discard.len(), 0);
    assert!(h.state().next_unsaved().is_some());
    h.state_mut().canvas.dirty = false;
    assert_eq!(h.state().next_unsaved(), Some(0), "the first one is asked about again");
}

/// The answer to the first save of an empty drawing landed on what was opened in its place.
#[test]
fn a_late_answer_never_lands_on_what_was_opened_in_an_empty_drawings_place() {
    let mut h = app();
    let mut d = gcarve_core::document::Document::default();
    d.add(gcarve_core::geom::make_rect(1.0, 1.0, 3.0, 3.0), None);
    let s = h.state_mut();
    s.cloud.busy = 1; // the save is on its way
    s.test_cloud_sent("", "Kitchen");
    s.open_copy(d, "Shared");
    s.test_cloud_landed("k1", "Kitchen");
    assert_eq!((s.cloud_id.as_str(), s.name.as_str(), s.canvas.dirty), ("", "Shared", true));
}

/// Two shared items taken quickly: the first one's arrival took the second off the account's list.
#[test]
fn only_what_arrived_is_taken_off_the_shared_list() {
    let (url, shelf) = server();
    let mut h = app();
    h.state_mut().test_from_account(&url, "id1", "Sign", 1);
    let ctx = h.ctx.clone();
    let project = project::save_project(&gcarve_core::document::Document::default());
    shelf.lock().unwrap().shares = vec![(1, project.clone()), (2, project), (3, "{\"app\":\"X\"}".into())];
    shelf.lock().unwrap().slow_ms = 200;
    h.state_mut().take_shared(&ctx, 1, true);
    h.state_mut().take_shared(&ctx, 2, true); // before the first has arrived
    until(&mut h, "the first", |a| a.cloud.busy == 0);
    assert_eq!(shelf.lock().unwrap().shares.iter().map(|s| s.0).collect::<Vec<_>>(), [2, 3]);
    // one that can't be opened stays
    h.state_mut().take_shared(&ctx, 3, true);
    until(&mut h, "the third", |a| a.cloud.busy == 0);
    assert_eq!(shelf.lock().unwrap().shares.len(), 2);
}

/// Two questions about one project, both answered "Replace it": the one refused after that was marked saved.
#[test]
fn two_replaces_of_one_project_at_once_lose_nothing() {
    let (url, shelf) = server();
    let mut h = app();
    draw(&mut h, 9.0);
    let theirs = project::save_project(&h.state().canvas.doc);
    shelf.lock().unwrap().docs.push(("id1".into(), "Sign".into(), theirs, 2)); // another computer's version 2
    h.state_mut().test_from_account(&url, "id1", "Sign", 1);
    draw(&mut h, 5.0);
    h.state_mut().new_tab();
    h.run_steps(2);
    h.state_mut().test_from_account(&url, "id1", "Sign", 1);
    draw(&mut h, 6.0);
    for i in [0, 1] {
        h.state_mut().test_tab(i);
        save(&mut h);
    }
    until(&mut h, "both refused", |a| a.refused.len() == 2 && a.cloud.busy == 0);
    shelf.lock().unwrap().slow_ms = 300;
    press(&mut h, "Replace it");
    assert!(h.state().cloud.busy > 0 && h.state().refused.len() == 1);
    until(&mut h, "the first is answered", |a| a.cloud.busy == 0 && a.cloud_saving.is_empty());
    press(&mut h, "Replace it");
    until(&mut h, "answered", |a| a.cloud.busy == 0 && a.cloud_saving.is_empty());
    let stored = at(&shelf.lock().unwrap().docs[0].2);
    for (i, x) in [(0, 5.0), (1, 6.0)] {
        h.state_mut().test_tab(i);
        assert!(stored == x || h.state().canvas.dirty, "tab {i} says saved, the account holds {stored}");
    }
}

/// Export is open and the list is clean; an assistant makes the cut deeper; Export was pressed: the files had the new cut,
/// and nobody had seen the finding.
#[test]
fn the_export_window_looks_again_when_the_drawing_changes_under_it() {
    let mut h = app();
    draw(&mut h, 9.0);
    let s = h.state_mut();
    let id = s.canvas.doc.shapes[0].id;
    s.canvas.doc.ops = vec![gcarve_core::document::Op { name: "P".into(), depth: 0.2, shape_ids: vec![id], ..Default::default() }];
    s.canvas.mutated();
    s.start_export(false, vec![true], None);
    let before = s.export.as_ref().unwrap().issues.len();
    s.canvas.doc.ops[0].depth = s.canvas.doc.material.t + 1.0;
    s.canvas.mutated();
    h.run_steps(2);
    let d = h.state().export.as_ref().unwrap();
    assert!(d.issues.len() > before && d.issues.iter().any(|i| i.contains("spoilboard")), "{:?}", d.issues);
    // one more toolpath: the window opens anew, with that one's cut in it
    let s = h.state_mut();
    s.canvas.doc.ops[0].depth = 0.2;
    let deep = gcarve_core::document::Op { name: "Q".into(), depth: s.canvas.doc.material.t + 1.0, ..s.canvas.doc.ops[0].clone() };
    s.canvas.doc.ops.insert(0, deep);
    s.canvas.mutated();
    let d = s.export.as_mut().unwrap();
    (d.tile, d.pick.keep[0]) = (true, false);
    h.run_steps(2);
    let d = h.state().export.as_ref().unwrap();
    assert!(d.tile && d.pick.keep == [false, false], "the settings stay, and the ticks go with their toolpaths: {:?}", d.pick.keep);
    // the drawing's style isn't here: an assistant is told, too
    h.state_mut().canvas.doc.material.post = "my-shop".into();
    let r = crate::mcp::handle(&mut McpHost(h.state_mut()), &serde_json::json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": "export_gcode", "arguments": {}}})).unwrap();
    assert!(r.to_string().contains("my-shop"), "{}", r.to_string().chars().take(300).collect::<String>());
}

/// The window was covered for longer than the assistant waits: it was told so and asks again. Not both.
#[test]
fn a_request_nobody_waits_for_is_not_carried_out() {
    let mut h = app();
    let (tx, rx) = std::sync::mpsc::channel();
    h.state_mut().mcp.rx = Some(rx);
    let ask = |given_up: bool| {
        let (reply, _answer) = std::sync::mpsc::channel();
        let body = r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"add_shapes","arguments":{"shapes":[{"type":"rect","x":1,"y":1,"w":2,"h":2}]}}}"#;
        let claim = crate::mcp::Claim::default();
        assert!(!given_up || claim.take());
        tx.send(crate::mcp::Incoming { claim, body: body.into(), reply }).unwrap();
    };
    let was = h.state().canvas.doc.shapes.len();
    ask(true);
    ask(false);
    h.run_steps(2);
    assert_eq!(h.state().canvas.doc.shapes.len(), was + 1);
}

/// A stranger's project names a file of this computer: it is not opened.
#[test]
fn an_opened_copy_reads_no_file_the_project_names() {
    let mut h = app();
    let stl = concat!(env!("CARGO_MANIFEST_DIR"), "/../../samples/pyramid.stl");
    let mut d = gcarve_core::document::Document::default();
    d.reliefs = vec![gcarve_core::document::Relief { id: 1, w: 2.0, h: 2.0, depth: 0.5, source: stl.into(), ..Default::default() }];
    h.state_mut().open_copy(d.clone(), "Shared");
    assert!(h.state().canvas.doc.reliefs[0].height.is_empty());
    dialogs::relief::rehydrate(&mut d);
    assert!(!d.reliefs[0].height.is_empty(), "one's own still are");
    d.reliefs[0].height.clear();
    d.reliefs[0].source = if cfg!(windows) { "//localhost/x/x.stl" } else { "/dev/zero" }.into();
    dialogs::relief::rehydrate(&mut d);
}

/// Ticks in the export window when an assistant changes the list under it.
#[test]
fn ticks_follow_their_toolpaths() {
    let op = |n: &str, depth: f64| gcarve_core::document::Op { name: n.into(), depth, ..Default::default() };
    let t = follow_ticks;
    // two of one name, the first one deleted: the other was left out, and stays so
    assert_eq!(t(&[op("Cut", 0.1), op("Cut", 0.2)], &[true, false], &[op("Cut", 0.2)], false), [false]);
    // renamed at its place; edited under its name; both at once with one deleted: rather not than unasked
    assert_eq!(t(&[op("A", 0.1), op("Drill", 0.2)], &[true, false], &[op("A", 0.1), op("Drill 5", 0.2)], false), [true, false]);
    assert_eq!(t(&[op("A", 0.1), op("B", 0.2)], &[false, true], &[op("B", 0.3), op("A", 0.1)], false), [true, false]);
    // a new one: into an export of everything, not into a folder's or a chosen few
    let (old, now) = ([op("A", 0.1), op("B", 0.2)], [op("New", 0.3), op("A", 0.1), op("B", 0.2)]);
    assert_eq!(t(&old, &[true, true], &now, false), [true, true, true]);
    assert_eq!(t(&old, &[true, true], &now, true), [false, true, true]);
    assert_eq!(t(&old, &[true, false], &now, false), [false, true, false]);
}

// ---- audit of 2026-12-31: open in 0.1.95 ----

fn one_rect(x: f64) -> gcarve_core::document::Document {
    let mut d = gcarve_core::document::Document::default();
    d.add(gcarve_core::geom::make_rect(x, 1.0, x + 2.0, 3.0), None);
    d
}

/// work-14a: "Restore" throws the old safety copy away at once, the new one follows 3 s later: a crash in between loses it.
#[test]
fn the_old_safety_copy_stays_until_the_new_one_is_written() {
    crate::store::in_memory();
    let mut h = app();
    crate::recover::save("Door", &project::save_project(&one_rect(3.0)));
    h.state_mut().recover = crate::recover::load();
    assert!(h.state().recover.is_some());
    h.run_steps(2);
    press(&mut h, "Restore");
    assert_eq!(h.state().canvas.doc.shapes.len(), 1, "{}", h.state().message);
    assert!(h.state().recover_kept == 0, "no new copy is written yet");
    assert!(crate::recover::load().is_some(), "restored, and no copy of it is left anywhere");
}

/// work-14b: two projects opened from Shared with Me one after the other: the second has the first one's `rev`, so it gets
/// no safety copy until it is edited, and it is off the account's list already.
#[test]
fn a_second_opened_copy_gets_a_safety_copy_too() {
    crate::store::in_memory();
    let mut h = app();
    let ctx = egui::Context::default();
    let a = h.state_mut();
    let tick = |a: &mut App, t: f64| ctx.run_ui(egui::RawInput { time: Some(t), ..Default::default() }, |ui| a.recover_tick(ui.ctx())).textures_delta.clear();
    a.open_copy(one_rect(1.0), "One");
    tick(a, 100.0);
    assert!(a.recover_at.is_some(), "the first one's copy is on its way");
    tick(a, 104.0);
    assert!(a.recover_at.is_none(), "and written");
    a.open_copy(one_rect(5.0), "Two");
    tick(a, 105.0);
    assert!(a.recover_at.is_some(), "the second one gets none");
}
