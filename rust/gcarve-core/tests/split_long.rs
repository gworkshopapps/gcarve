//! Long files in parts (ticket #526): the parts together cut exactly what the one file cuts, in the same order. All that
//! is new is up in the air, or a slow way straight down where the bit has been that deep before.
use gcarve_core::document::Document;
use gcarve_core::gcode::parse_program;
use gcarve_core::pipeline::{self, Pick, Tiling};
use gcarve_core::postdef::{find_post, post_library, PostDef};
use gcarve_core::project::load_project;
use std::path::PathBuf;

fn sample(name: &str) -> Document {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    load_project(&std::fs::read_to_string(root.join("samples").join(name)).unwrap()).unwrap()
}
/// a 3D job whose finishing hardly ever lifts: a round hill from a picture's worth of heights
fn hill() -> Document {
    use gcarve_core::document::{Op, OpType, Relief, Tool, ToolType};
    let mut d = Document::default();
    (d.material.w, d.material.h, d.material.t) = (6.0, 6.0, 0.75);
    d.sync_sheet();
    let n = 120;
    let height = (0..n * n).map(|i| { let (x, y) = ((i % n) as f64 / 60.0 - 1.0, (i / n) as f64 / 60.0 - 1.0); (1.0 - (x * x + y * y)).max(0.0).sqrt() as f32 }).collect();
    d.reliefs.push(Relief { id: 1, name: "hill".into(), x: 1.0, y: 1.0, w: 4.0, h: 4.0, depth: 0.4, nx: n, ny: n, height, ..Default::default() });
    d.tools = vec![Tool { name: "Ball".into(), kind: ToolType::BallNose, diameter: 0.125, feed_xy: 60.0, feed_z: 20.0, rpm: 18000, stepdown: 0.1, ..Default::default() }, Tool { name: "Mill".into(), diameter: 0.25, feed_xy: 100.0, feed_z: 30.0, rpm: 16000, stepdown: 0.2, ..Default::default() }];
    d.ops.push(Op { kind: OpType::Relief, name: "Hill".into(), tool: 0, clear_tool: 1, rough: true, relief: 1, stepover: 0.15, allowance: 0.03, ..Default::default() });
    d
}

type M = ([f64; 3], [f64; 3], bool, f64);
fn moves(text: &str) -> Option<(Vec<M>, bool)> {
    let p = parse_program(text, 400.0);
    p.errors.is_empty().then(|| (p.motions.iter().filter(|m| !m.machine_coords).map(|m| ([m.from.x, m.from.y, m.from.z], [m.to.x, m.to.y, m.to.z], m.kind == gcarve_core::job::MoveType::Rapid, m.feed)).collect(), p.spindle_off_at_end))
}
fn near(a: &[f64; 3], b: &[f64; 3]) -> bool {
    a.iter().zip(b).all(|(a, b)| (a - b).abs() < 2e-3)
}

/// is `p` on the straight way from `a` to `b`?
fn on(a: &[f64; 3], b: &[f64; 3], p: &[f64; 3]) -> bool {
    let l2: f64 = (0..3).map(|k| (b[k] - a[k]).powi(2)).sum();
    let f = if l2 > 0.0 { ((0..3).map(|k| (p[k] - a[k]) * (b[k] - a[k])).sum::<f64>() / l2).clamp(0.0, 1.0) } else { 0.0 };
    near(&[a[0] + (b[0] - a[0]) * f, a[1] + (b[1] - a[1]) * f, a[2] + (b[2] - a[2]) * f], p)
}

/// returns the number of files split and checked by their moves
fn check(who: &str, d: &Document, post: &PostDef, max: f64, raise: f64, tiling: Option<Tiling>, ghost: bool) -> usize {
    let gen = pipeline::regenerate(d);
    let run = |max_minutes: f64| pipeline::export_picked(d, &gen, "p", "t", raise, post, tiling, ghost, &Pick { max_minutes, ..Default::default() });
    let (one, many) = (run(0.0), run(max));
    assert_eq!(one.safety, many.safety.iter().filter(|s| !s.contains("longer than the limit")).cloned().collect::<Vec<_>>(), "{who}");
    let names: std::collections::HashSet<_> = many.files.iter().map(|f| &f.filename).collect();
    assert_eq!(names.len(), many.files.len(), "{who}: every file its own name");
    assert_eq!(many.files.len(), many.plan.len());
    let up = if ghost || raise > 0.0 { raise.max(pipeline::air_cut_raise(d)) } else { 0.0 };
    let table = d.material.z_bottom;
    let mut checked = 0;
    let mut rest = many.files.iter().peekable();
    for whole in &one.files {
        let mut files = vec![rest.next().unwrap_or_else(|| panic!("{who}: a file is missing"))];
        let of = |t: &str| t.split("_PART1of").nth(1).and_then(|n| n.split('.').next()?.parse::<usize>().ok());
        let Some(n) = of(&files[0].filename) else {
            assert_eq!(files[0].text, whole.text, "{who}: a short file stays as it was");
            continue;
        };
        files.extend((1..n).map(|_| rest.next().unwrap()));
        for (k, f) in files.iter().enumerate() {
            assert!(f.filename.contains(&format!("_PART{}of{n}.", k + 1)), "{who}: {}", f.filename);
            assert!(post.comment.is_empty() || f.text.to_uppercase().contains(&format!("PART {} OF {n}", k + 1)), "{who}: the header says which part it is");
        }
        let (Some((w, off)), Some(p)) = (moves(&whole.text), files.iter().map(|f| moves(&f.text)).collect::<Option<Vec<_>>>()) else { continue };
        if w.is_empty() || !off {
            continue; // a dialect our reader doesn't know: the same moves were checked in the ones it does
        }
        checked += 1;
        let top = up + if table { d.material.t } else { 0.0 };
        let mut at = 0;
        for (k, (part, off)) in p.iter().enumerate() {
            assert!(off, "{who}: part {} leaves the spindle on", k + 1);
            assert!(part.last().unwrap().1[2] > top - up + 1e-6, "{who}: part {} ends with the bit over the board", k + 1);
            for (i, m) in part.iter().enumerate() {
                let deep = m.1[2] < top - 1e-6;
                if m.2 {
                    assert!(m.1[2] > top - up - 1e-6 || w.iter().any(|x| x.2 && near(&x.1, &m.1)), "{who}: part {} goes down to {:?} at rapid speed", k + 1, m.1);
                }
                let mut next = at;
                while w.get(next).is_some_and(|x| x.1[2] >= top - 1e-6 && x.0[2] >= top - 1e-6 && !near(&x.1, &m.1)) { next += 1; } // travel the parts do in their own way
                // the one file's own way down, from the part's higher lift: no faster than there
                let straight = |x: &M| (x.0[0] - x.1[0]).hypot(x.0[1] - x.1[1]) < 2e-3 && x.0[2] >= top - 1e-6;
                let its_own = |x: &M| straight(x) && straight(m) && m.0[2] >= x.0[2] - 1e-6 && m.3 <= x.3 + 0.1;
                if w.get(next).is_some_and(|x| near(&x.1, &m.1) && (x.2 == m.2) && (near(&x.0, &m.0) || !deep || its_own(x))) {
                    at = next + 1;
                } else if deep && !m.2 {
                    let down = (m.0[0] - m.1[0]).hypot(m.0[1] - m.1[1]) < 2e-3;
                    let done = || w[..at].iter().rev().take(4000).filter(|x| !x.2);
                    let again = done().any(|x| near(&x.1, &m.1) && on(&x.0, &x.1, &m.0));
                    // straight down: onto a cut that was made already, at the feed for going down
                    let was = if done().any(|x| on(&x.0, &x.1, &m.1)) { m.1[2] } else { f64::MAX };
                    if !again && down {
                        let slow = w.iter().filter(|x| !x.2 && x.1[2] < x.0[2] - 1e-3 && (x.0[0] - x.1[0]).hypot(x.0[1] - x.1[1]) < 2e-3).map(|x| x.3).fold(f64::MIN, f64::max);
                        assert!(slow == f64::MIN || m.3 <= slow + 0.1, "{who}: part {} goes down at {} in/min, the one file at {slow} at most", k + 1, m.3);
                    }
                    assert!(k > 0 && (again || down && was < m.1[2] + 2e-3), "{who}: part {} move {i} {:?} -> {:?} cuts something the one file does not ({was})", k + 1, m.0, m.1);
                }
            }
        }
        assert!(w[at..].iter().all(|x| x.1[2] >= top - 1e-6 && x.0[2] >= top - 1e-6 || x.0[2] < x.1[2]), "{who}: {} moves of the one file are in no part", w.len() - at);
    }
    assert!(rest.next().is_none());
    checked
}

#[test]
fn the_parts_cut_exactly_what_the_one_file_cuts_in_every_style() {
    let docs = [("showcase", sample("showcase.tlp"), 0.7), ("hill", hill(), 2.0)];
    let posts: Vec<&PostDef> = post_library().iter().filter(|p| p.plasma.is_empty()).collect();
    let checked: Vec<usize> = std::thread::scope(|s| {
        let hands: Vec<_> = (0..2).map(|w| { let (docs, posts) = (&docs, &posts); s.spawn(move || {
            let mut n = 0;
            for (i, post) in posts.iter().enumerate().filter(|(i, _)| i % 2 == w) {
                for (name, d, max) in docs {
                    n += check(&format!("{} {name}", post.id), d, post, *max, 0.0, None, false);
                }
                if i % 9 == 0 {
                    n += check(&format!("{} ghost", post.id), &docs[0].1, post, 0.7, 0.0, None, true);
                    n += check(&format!("{} air", post.id), &docs[1].1, post, 2.0, 1.5, None, false);
                }
            }
            n
        }) }).collect();
        hands.into_iter().map(|h| h.join().unwrap()).collect()
    });
    println!("{checked:?} files checked move by move in {} styles", posts.len());
    assert!(checked.iter().sum::<usize>() > 100);
}

#[test]
fn parts_keep_to_the_limit_and_the_table_zero_tiles_and_setup_sheet_work() {
    let post = find_post("grbl-in").or_else(|| post_library().iter().find(|p| p.controller.contains("GRBL"))).unwrap();
    let mut d = hill();
    let gen = pipeline::regenerate(&d);
    let mo = pipeline::motion(&d);
    let pick = |max_minutes: f64| Pick { max_minutes, ..Default::default() };
    for max in [1.0, 2.0, 3.5, 7.0] {
        let jobs = pipeline::all_jobs(&d, &gen, "p", "t");
        let (parts, whole) = gcarve_core::split::split_jobs(jobs, false, max, mo, 0.0);
        assert!(whole.is_empty());
        for (_, j) in &parts {
            let t: f64 = j.toolpaths.iter().map(|t| gcarve_core::order::estimate_minutes_with(t, t.feed_xy, t.feed_z, mo)).sum();
            assert!(t <= max * 1.03 + 0.05, "{} takes {t:.2} of {max} min", j.filename);
        }
        assert!(parts.len() > 1, "{max}: {}", parts.len());
    }
    // zero on the table, tiles
    d.material.z_bottom = true;
    d.sync_sheet();
    assert!(check("table", &d, post, 2.0, 0.0, None, false) > 0);
    d.material.z_bottom = false;
    d.sync_sheet();
    check("tiles", &d, post, 1.0, 0.0, Some(Tiling { along_x: true, len: 3.0, overlap: 0.5 }), false);
    // the setup sheet names the same files
    let r = pipeline::export_picked(&d, &gen, "p", "t", 0.0, post, None, false, &pick(3.0));
    let html = pipeline::setup_sheet_picked(&d, &gen, "p", "d", 0.0, post, &[], &pick(3.0), &mut |_, _| None);
    assert!(r.files.len() > 2 && r.files.iter().all(|f| html.contains(&f.filename)), "{:?}", r.files.iter().map(|f| &f.filename).collect::<Vec<_>>());
    assert!(html.contains("home it"));
    // a rotary job stays whole and says so
    d.material.rotary = Some(3.0);
    d.sync_sheet();
    let r = pipeline::export_picked(&d, &pipeline::regenerate(&d), "p", "t", 0.0, post, None, false, &pick(1.0));
    assert!(r.files.iter().all(|f| !f.filename.contains("PART")) && r.safety.iter().any(|s| s.contains("not split")), "{:?}", r.safety);
}

/// Review of 2026-12-30: the bit was lifted out of the middle of cuts it can't leave upwards.
fn slots(op: gcarve_core::document::Op) -> Document {
    let mut d = Document::default();
    (d.material.w, d.material.h, d.material.t) = (30.0, 10.0, 0.75);
    d.sync_sheet();
    d.tools = vec![gcarve_core::document::Tool { name: "Keyhole".into(), diameter: 0.375, feed_xy: 20.0, feed_z: 10.0, rpm: 16000, stepdown: 0.5, own_feeds: true, ..Default::default() }];
    d.material.auto_feeds = false;
    let ids: Vec<i32> = (0..3).map(|k| {
        let y = 2.0 + 3.0 * k as f64;
        let c = if op.keyhole { gcarve_core::geom::Contour { nodes: vec![gcarve_core::geom::Node { p: gcarve_core::geom::pt(2.0, y), ..Default::default() }, gcarve_core::geom::Node { p: gcarve_core::geom::pt(26.0, y), ..Default::default() }], closed: false } } else { gcarve_core::geom::make_rect(2.0, y, 26.0, y + 1.5) };
        d.shapes.push(gcarve_core::document::Shape { id: k + 1, c, ..Default::default() });
        k + 1
    }).collect();
    d.ops.push(gcarve_core::document::Op { shape_ids: ids, tool: 0, ..op });
    d
}

#[test]
fn the_bit_only_leaves_a_slot_where_it_went_in() {
    use gcarve_core::document::{Op, OpType, Side};
    let post = find_post("grbl-in").unwrap();
    let keyhole = Op { kind: OpType::Profile, name: "Keyhole".into(), keyhole: true, depth: 0.375, ..Default::default() };
    // cutter compensation: G41 would come on along the finished wall
    let comp = Op { kind: OpType::Profile, name: "Comp".into(), cutter_comp: true, side: Side::Outside, depth: 0.5, ..Default::default() };
    for (who, op) in [("keyhole", keyhole), ("compensation", comp)] {
        let d = slots(op);
        let gen = pipeline::regenerate(&d);
        for max in [1.0, 2.0, 3.0, 4.0, 6.0, 7.0] {
            let run = |max_minutes: f64| pipeline::export_picked(&d, &gen, "p", "t", 0.0, post, None, false, &Pick { max_minutes, ..Default::default() });
            let lifts = |text: &str| moves(text).unwrap().0.iter().filter(|m| m.0[2] < -1e-6 && m.1[2] > 0.0).map(|m| m.0).collect::<Vec<_>>();
            let whole: Vec<_> = run(0.0).files.iter().flat_map(|f| lifts(&f.text)).collect();
            let r = run(max);
            for f in &r.files {
                for l in lifts(&f.text) {
                    assert!(whole.iter().any(|w| near(w, &l)), "{who}, {max} min, {}: the bit is lifted out at {l:?}, in the middle of a cut", f.filename);
                }
            }
            assert!(max > 1.0 || r.safety.iter().any(|s| s.contains("longer than the limit")), "{who}: a part over the limit is said: {:?}", r.safety);
        }
    }
}

#[test]
fn the_restart_notes_say_where_z_zero_is() {
    let post = find_post("grbl-in").unwrap();
    for table in [false, true] {
        let mut d = hill();
        d.material.z_bottom = table;
        d.sync_sheet();
        let r = pipeline::export_picked(&d, &pipeline::regenerate(&d), "p", "t", 0.0, post, None, false, &Pick { max_minutes: 2.0, ..Default::default() });
        let part = &r.files.iter().find(|f| f.filename.contains("PART2of")).unwrap().text;
        let head: Vec<&str> = part.lines().take(30).filter(|l| l.to_lowercase().contains("table") || l.to_lowercase().contains("touch off")).collect();
        assert!(!head.is_empty());
        if !table {
            // zeroing Z on the table under a board whose top is zero sends the bit a board thickness too deep
            assert!(head.iter().filter(|l| l.to_lowercase().contains("table")).all(|l| l.to_lowercase().contains("minus the board thickness")), "{head:?}");
        }
        assert!(!part.contains("same corner"), "the zero needn't be at a corner");
        let long: Vec<&str> = part.lines().filter(|l| l.len() >= 80 && !l.contains("measure it")).collect();
        assert!(long.is_empty(), "grbl takes no longer lines: {long:?}");
    }
}

#[test]
fn the_setup_sheet_is_split_like_the_files() {
    let post = find_post("grbl-in").unwrap();
    for (who, rotary, merge) in [("plain", None, false), ("rotary", Some(3.0), false), ("merged", None, true)] {
        let mut d = if merge { sample("showcase.tlp") } else { hill() };
        (d.material.rotary, d.material.merge) = (rotary, merge);
        d.sync_sheet();
        for s in &mut d.sheets { s.merge = merge; }
        let gen = pipeline::regenerate(&d);
        let pick = Pick { max_minutes: 0.7, ..Default::default() };
        let r = pipeline::export_picked(&d, &gen, "p", "t", 0.0, post, None, false, &pick);
        let names: Vec<String> = (0..r.files.len()).map(|k| format!("typed{k:02}.nc")).collect();
        let html = pipeline::setup_sheet_picked(&d, &gen, "p", "d", 0.0, post, &names, &pick, &mut |_, _| None);
        let at: Vec<usize> = names.iter().map(|n| html.find(n.as_str()).unwrap_or_else(|| panic!("{who}: {n} is not on the setup sheet"))).collect();
        for (k, (bit, _)) in r.plan.iter().enumerate() {
            // the bit named nearest to the file, in its own row
            let end = at.get(k + 1).copied().unwrap_or(html.len());
            assert!(html[at[k]..end].contains(&bit.replace('"', "&quot;")) || html[at[k].saturating_sub(400)..end].contains(bit.as_str()), "{who}: {} is cut with {bit}, the setup sheet says otherwise: {}", names[k], &html[at[k]..end.min(at[k] + 500)]);
        }
        assert!(!html.contains("_PART"), "{who}: more files on the sheet than were written");
    }
}
