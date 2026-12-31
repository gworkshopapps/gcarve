#![allow(clippy::field_reassign_with_default)]
//! Review of 2026-12-30: G-code that could cut a part free too early, start too low, or cut too deep at once.
use gcarve_core::cam::generate;
use gcarve_core::document::{Document, Entry, Material, Op, OpType, Shape, Side, Tool};
use gcarve_core::gcode::parse_program;
use gcarve_core::geom::{make_ellipse, make_rect, pt, Contour, Node, Rect};
use gcarve_core::job::{MoveType, Toolpath};
use gcarve_core::pipeline::{self, Pick};
use gcarve_core::postdef::{find_post, post_library};
use gcarve_core::sim::{sim_stamp, HeightField};

fn mill() -> Tool {
    Tool { name: "Mill".into(), diameter: 0.25, stepdown: 0.25, feed_xy: 100.0, feed_z: 30.0, rpm: 16000, own_feeds: true, ..Default::default() }
}
fn board(w: f64, h: f64) -> Material {
    Material { w, h, t: 0.75, auto_feeds: false, ..Default::default() }
}
fn doc(m: Material, shapes: Vec<Contour>, ops: Vec<Op>) -> Document {
    let mut d = Document::default();
    d.material = m;
    d.tools = vec![mill()];
    d.shapes = shapes.into_iter().enumerate().map(|(i, c)| Shape { id: i as i32 + 1, c, ..Default::default() }).collect();
    d.ops = ops;
    d.sync_sheet();
    d
}
/// the box of every stretch cut between two lifts, in order
fn laps(tp: &Toolpath) -> Vec<Rect> {
    let (mut out, mut p, mut down) = (Vec::<Rect>::new(), pt(0.0, 0.0), false);
    for m in &tp.moves {
        p = pt(m.x.unwrap_or(p.x), m.y.unwrap_or(p.y));
        if m.kind == MoveType::Rapid {
            down = false;
        } else {
            if !down {
                out.push(Rect::default());
            }
            down = true;
            out.last_mut().unwrap().add(p);
        }
    }
    out
}

#[test]
fn the_onion_skin_of_the_holes_is_cut_before_the_outline_wherever_the_part_lies() {
    let op = Op { kind: OpType::Profile, name: "Out".into(), side: Side::Outside, depth: 0.75, skin: 0.02, ..Default::default() };
    for (x, y) in [(1.0, 1.0), (11.0, 1.0), (1.0, 11.0), (20.0, 1.0), (11.0, 11.0), (20.0, 11.0)] {
        let hole = |dx: f64, dy: f64| make_ellipse(x + dx, y + dy, 0.25, 0.25);
        let shapes = vec![make_rect(x, y, x + 8.0, y + 8.0), hole(1.0, 1.0), hole(1.0, 7.0), hole(7.0, 1.0), hole(7.0, 7.0)];
        let r = generate(&op, &mill(), &shapes, &board(30.0, 30.0), None);
        let boxes = laps(r.paths.last().filter(|p| p.name == "Out (skin)").expect("a skin lap"));
        assert_eq!(boxes.len(), 5);
        assert!(boxes[4].w() > 8.0, "part at {x}, {y}: the outline is cut as number {} of 5", boxes.iter().position(|b| b.w() > 8.0).unwrap() + 1);
    }
}

type M = ([f64; 3], [f64; 3], bool);
fn moves(text: &str) -> Option<Vec<M>> {
    let p = parse_program(text, 400.0);
    p.errors.is_empty().then(|| p.motions.iter().filter(|m| !m.machine_coords).map(|m| ([m.from.x, m.from.y, m.from.z], [m.to.x, m.to.y, m.to.z], m.kind == MoveType::Rapid)).collect())
}

#[test]
fn merged_toolpaths_keep_holes_before_outlines_and_start_high() {
    let post = find_post("grbl-in").unwrap();
    // the hole lies further from the start than the outline does
    let through = |name: &str, side, id| Op { kind: OpType::Profile, name: name.into(), side, depth: 0.75, tabs: false, shape_ids: vec![id], ..Default::default() };
    let mut m = board(12.0, 12.0);
    m.merge = true;
    let d = doc(m.clone(), vec![make_ellipse(5.0, 5.0, 0.5, 0.5), make_rect(1.0, 1.0, 9.0, 9.0)], vec![through("Holes", Side::Inside, 1), through("Cut out", Side::Outside, 2)]);
    let r = pipeline::export_picked(&d, &pipeline::regenerate(&d), "p", "t", 0.0, post, None, false, &Pick::default());
    assert_eq!(r.files.len(), 1);
    let ms = moves(&r.files[0].text).unwrap();
    let hole = ms.iter().rposition(|m| !m.2 && (m.1[0] - 5.0).hypot(m.1[1] - 5.0) < 1.0).unwrap();
    let outline = ms.iter().position(|m| !m.2 && m.1[2] < 0.0 && (m.1[0] - 5.0).hypot(m.1[1] - 5.0) > 3.0).unwrap();
    assert!(hole < outline, "the part is cut free before its hole is done");
    // a second pocket over the same spot, deeper: it stays after the first one
    let pocket = |name: &str, id, depth| Op { kind: OpType::Pocket, name: name.into(), depth, stepover: 0.4, shape_ids: vec![id], ..Default::default() };
    for table in [false, true] {
        m.z_bottom = table;
        let d = doc(m.clone(), vec![make_rect(6.0, 6.0, 8.0, 8.0), make_rect(1.0, 1.0, 3.0, 3.0)], vec![pocket("Far", 1, 0.2), pocket("Near", 2, 0.2)]);
        let r = pipeline::export_picked(&d, &pipeline::regenerate(&d), "p", "t", 0.0, post, None, false, &Pick::default());
        let ms = moves(&r.files[0].text).unwrap();
        let lift = d.material.safe_z + if table { 0.75 } else { 0.0 };
        let first = ms.iter().find(|m| m.1[2] != m.0[2]).unwrap();
        assert!(first.1[2] > lift - 1e-3, "table {table}: the file starts at Z {} instead of {lift}", first.1[2]);
    }
}

#[test]
fn no_style_goes_below_the_board_top_before_the_first_cut() {
    let pocket = Op { kind: OpType::Pocket, name: "P".into(), depth: 0.2, stepover: 0.4, shape_ids: vec![1], ..Default::default() };
    let mut m = board(12.0, 12.0);
    (m.z_bottom, m.t) = (true, 1.5);
    let d = doc(m, vec![make_rect(3.0, 3.0, 5.0, 5.0)], vec![pocket]);
    let gen = pipeline::regenerate(&d);
    let mut bad = Vec::new();
    for post in post_library().iter().filter(|p| p.plasma.is_empty()) {
        let r = pipeline::export_picked(&d, &gen, "p", "t", 0.0, post, None, false, &Pick::default());
        // (a machine that takes mm wakes up in mm: a header that moves before its G21 is no inch program)
        let Some(ms) = moves(&format!("{}\n{}", if post.inches { "G20" } else { "G21" }, r.files[0].text)) else { continue };
        for m in ms.iter().take_while(|m| m.2) {
            if m.1[2] != m.0[2] && m.1[2] < 1.5 {
                bad.push(format!("{}: Z {:.3}", post.id, m.1[2]));
            }
        }
    }
    assert!(bad.is_empty(), "the board is 1.5 thick, zero on the table: {bad:?}");
}

/// the most wood over the middle of the bit on any sideways move
fn deepest_bite(paths: &[Toolpath], t: &Tool, w: f64, h: f64) -> (f64, [f64; 2]) {
    let res = 0.01;
    let (nx, ny) = ((w / res) as i32, (h / res) as i32);
    let mut hf = HeightField { nx, ny, res, x0: 0.0, y0: 0.0, depth: vec![0.0; (nx * ny) as usize] };
    let mut worst = (0.0, [0.0; 2]);
    for tp in paths {
        let mut p = [0.0; 3];
        for m in &tp.moves {
            let q = [m.x.unwrap_or(p[0]), m.y.unwrap_or(p[1]), m.z.unwrap_or(p[2])];
            if m.kind != MoveType::Rapid {
                let l = (q[0] - p[0]).hypot(q[1] - p[1]);
                let n = (l / 0.05).ceil().max(1.0) as i32;
                for k in 1..=n {
                    let at = |f: f64| [p[0] + (q[0] - p[0]) * f, p[1] + (q[1] - p[1]) * f, p[2] + (q[2] - p[2]) * f];
                    let (a, b) = (at((k - 1) as f64 / n as f64), at(k as f64 / n as f64));
                    // wood just inside the bit's front edge, before this little step cuts it
                    let ahead = if l > 1e-6 { [b[0] + (q[0] - p[0]) / l * 0.1, b[1] + (q[1] - p[1]) / l * 0.1] } else { [b[0], b[1]] };
                    let bite = -(hf.sample(ahead[0], ahead[1]) as f64) - b[2];
                    if l > 1e-6 && bite > worst.0 {
                        worst = (bite, [b[0], b[1]]);
                    }
                    sim_stamp(&mut hf, t, a[0], a[1], a[2], b[0], b[1], b[2]);
                }
            }
            p = q;
        }
    }
    worst
}

fn poly(p: &[(f64, f64)]) -> Contour {
    Contour { nodes: p.iter().map(|&(x, y)| Node { p: pt(x, y), ..Default::default() }).collect(), closed: true }
}

#[test]
fn the_separate_last_pass_never_meets_the_full_depth_in_a_narrow_place() {
    let t = Tool { stepdown: 0.125, ..mill() };
    // a square with a slot the bit fits in, but not with the allowance beside it; and the same as a notch in an outline
    let inside = poly(&[(1.0, 1.0), (3.0, 1.0), (3.0, 1.865), (4.0, 1.865), (4.0, 2.135), (3.0, 2.135), (3.0, 3.0), (1.0, 3.0)]);
    let outside = poly(&[(1.0, 1.0), (4.0, 1.0), (4.0, 1.865), (3.0, 1.865), (3.0, 2.135), (4.0, 2.135), (4.0, 3.0), (1.0, 3.0)]);
    let plain = make_rect(1.0, 1.0, 4.0, 3.0);
    for (who, side, shape) in [("inside", Side::Inside, inside), ("outside", Side::Outside, outside), ("plain", Side::Outside, plain)] {
        let op = Op { kind: OpType::Profile, name: "P".into(), side, depth: 0.75, allowance: 0.02, tabs: false, ..Default::default() };
        let r = generate(&op, &t, &[shape], &board(5.0, 4.0), None);
        let (bite, at) = deepest_bite(&r.paths, &t, 5.0, 4.0);
        assert!(bite < 0.125 + 0.01, "{who}: {bite:.3} in of wood at once at {at:?}, the pass depth is 0.125");
        // and where there is room, the last lap still goes round at full depth in one go
        if who == "plain" {
            let full = r.paths[0].moves.iter().filter(|m| m.kind != MoveType::Rapid && m.z == Some(-0.75)).count();
            assert!(full > 4);
        }
    }
}

#[test]
fn a_pocket_ramps_in_as_the_form_says_and_leaves_a_flat_floor() {
    for (w, h, stepover, pass, ramp) in [(4.0, 1.25, 0.4, 0.25, 2.0), (4.0, 1.0, 0.5, 0.125, 1.0), (6.0, 0.4, 0.4, 0.25, 2.0), (2.0, 2.0, 0.4, 0.125, 1.0)] {
        for entry in [Entry::Ramp, Entry::Spiral] {
            let t = Tool { stepdown: pass, ..mill() };
            let op = Op { kind: OpType::Pocket, name: "P".into(), depth: 0.25, stepover, entry, ramp_length: ramp, ..Default::default() };
            let r = generate(&op, &t, &[make_rect(1.0, 1.0, 1.0 + w, 1.0 + h)], &board(8.0, 4.0), None);
            let mut hf = HeightField { nx: 800, ny: 400, res: 0.01, x0: 0.0, y0: 0.0, depth: vec![0.0; 320_000] };
            let mut p = [0.0; 3];
            for m in &r.paths[0].moves {
                let q = [m.x.unwrap_or(p[0]), m.y.unwrap_or(p[1]), m.z.unwrap_or(p[2])];
                if m.kind != MoveType::Rapid {
                    // straight down only through what is cut already (0.001 for the first bit of the ramp)
                    if (q[0] - p[0]).hypot(q[1] - p[1]) < 1e-6 && q[2] < p[2] {
                        assert!(-(hf.sample(q[0], q[1]) as f64) - q[2] < 0.02, "{entry:?} {w} x {h}: plunges to {} at {:.2}, {:.2}", q[2], q[0], q[1]);
                    }
                    sim_stamp(&mut hf, &t, p[0], p[1], p[2], q[0], q[1], q[2]);
                }
                p = q;
            }
            // where a ring ends is where the next way starts: no stay-down move may leave the pocket
            let inset = 0.125 - 1e-6;
            let (mut a, mut low) = ([0.0; 2], false);
            for m in &r.paths[0].moves {
                let b = [m.x.unwrap_or(a[0]), m.y.unwrap_or(a[1])];
                if m.kind != MoveType::Rapid && low {
                    assert!((1.0 + inset..=1.0 + w - inset).contains(&b[0]) && (1.0 + inset..=1.0 + h - inset).contains(&b[1]), "{b:?}");
                }
                low = m.kind != MoveType::Rapid;
                a = b;
            }
            // the whole floor, less the corners the round bit can't reach
            let mut high: f64 = 0.0;
            for i in 0..(w * 50.0) as i32 {
                for j in 0..(h * 50.0) as i32 {
                    let (x, y) = (i as f64 / 50.0 + 0.01, j as f64 / 50.0 + 0.01);
                    if (x < 0.13 || x > w - 0.13) && (y < 0.13 || y > h - 0.13) {
                        continue;
                    }
                    high = high.max(0.25 - hf.sample(1.0 + x, 1.0 + y) as f64);
                }
            }
            assert!(high < 0.005, "{entry:?} {w} x {h}, stepover {stepover}: {high:.3} in of wood is left on the floor");
        }
    }
}

#[test]
fn a_work_offset_a_style_cannot_write_is_said() {
    let pocket = Op { kind: OpType::Pocket, name: "P".into(), depth: 0.2, stepover: 0.4, shape_ids: vec![1], ..Default::default() };
    let mut m = board(12.0, 12.0);
    m.fixture = 55;
    let d = doc(m, vec![make_rect(3.0, 3.0, 5.0, 5.0)], vec![pocket]);
    let gen = pipeline::regenerate(&d);
    for post in post_library().iter().filter(|p| p.plasma.is_empty()) {
        let r = pipeline::export_picked(&d, &gen, "p", "t", 0.0, post, None, false, &Pick::default());
        let written = r.files.iter().all(|f| f.text.contains("G55"));
        assert!(written || r.safety.iter().any(|s| s.contains("G55")), "{}: the file runs at another zero and nobody says so", post.id);
    }
}

#[test]
fn a_change_block_without_m6_lifts_for_the_new_bit() {
    let mut p = find_post("grbl-m6-in").unwrap().clone();
    p.id = "mine".into();
    p.tool_change = "M5\nG0 Z{SAFEZ}\nT{TOOLNUM}\nM3 S{RPM}\n".into(); // the lift is before the new bit
    let pocket = |id: i32, tool| Op { kind: OpType::Pocket, name: format!("P{id}"), depth: 0.2, stepover: 0.4, tool, shape_ids: vec![id], ..Default::default() };
    let mut d = doc(board(12.0, 12.0), vec![make_rect(3.0, 3.0, 5.0, 5.0), make_rect(7.0, 7.0, 9.0, 9.0)], vec![pocket(1, 0), pocket(2, 1)]);
    d.tools.push(Tool { name: "Other".into(), diameter: 0.125, ..mill() });
    let r = pipeline::export_picked(&d, &pipeline::regenerate(&d), "p", "t", 0.0, &p, None, false, &Pick::default());
    let text = &r.files[0].text;
    let after = &text[text.find("T2").unwrap()..];
    let first = after.lines().find(|l| l.starts_with("G0")).unwrap();
    assert!(first.contains('Z') && !first.contains('X'), "the new bit goes sideways first: {first}");
}

#[test]
fn every_style_writes_the_feeds_that_were_set() {
    let pocket = Op { kind: OpType::Pocket, name: "P".into(), depth: 0.2, stepover: 0.4, entry: Entry::Plunge, shape_ids: vec![1], ..Default::default() };
    let mut d = doc(board(12.0, 12.0), vec![make_rect(3.0, 3.0, 5.0, 5.0)], vec![pocket]);
    (d.tools[0].feed_xy, d.tools[0].feed_z) = (27.0, 4.0);
    let gen = pipeline::regenerate(&d);
    let mut seen = 0;
    for post in post_library().iter().filter(|p| p.plasma.is_empty()) {
        let r = pipeline::export_picked(&d, &gen, "p", "t", 0.0, post, None, false, &Pick::default());
        // the F words themselves, back in inches a minute
        let k = post.feed_scale * if post.inches { 1.0 } else { 25.4 };
        let feeds: Vec<f64> = r.files[0].text.lines().filter(|l| !l.trim_start().starts_with(['(', '[', ';', '/', '\''])).filter_map(|l| { let i = l.rfind('F')?; l[i + 1..].split(|c: char| !c.is_ascii_digit() && c != '.').next()?.parse::<f64>().ok() }).map(|f| f / k).filter(|f| *f > 0.0).collect();
        if feeds.is_empty() {
            continue; // ShopBot, Roland, Heidenhain write speeds in their own way
        }
        seen += 1;
        for f in [27.0, 4.0] {
            assert!(feeds.iter().any(|g| (g / f - 1.0).abs() < 0.03), "{}: {f} in/min is written as one of {:?}", post.id, &feeds[..feeds.len().min(4)]);
        }
    }
    assert!(seen > 80, "{seen}");
}

#[test]
fn a_rotary_job_takes_as_long_as_before_it_is_wrapped() {
    let pocket = Op { kind: OpType::Pocket, name: "P".into(), depth: 0.1, stepover: 0.4, shape_ids: vec![1], ..Default::default() };
    let minutes = |rotary| {
        let mut m = board(12.0, 9.42);
        m.rotary = rotary;
        let d = doc(m, vec![make_rect(1.0, 1.0, 11.0, 8.0)], vec![pocket.clone()]);
        let r = pipeline::export_picked(&d, &pipeline::regenerate(&d), "p", "t", 0.0, find_post("grbl-in").unwrap(), None, false, &Pick::default());
        r.plan[0].1.clone()
    };
    assert_eq!(minutes(None), minutes(Some(3.0)));
}

#[test]
fn tabs_that_end_in_the_spoilboard_are_said() {
    let warned = |depth: f64, tab_height: f64| {
        let op = Op { kind: OpType::Profile, name: "P".into(), side: Side::Outside, depth, tabs: true, tab_count: 4, tab_width: 0.5, tab_height, ..Default::default() };
        generate(&op, &mill(), &[make_rect(2.0, 2.0, 8.0, 8.0)], &board(12.0, 12.0), None).warnings.iter().any(|w| w.contains("into the spoilboard"))
    };
    assert!(warned(0.8125, 0.06), "no tab is left in the board");
    assert!(!warned(0.8125, 0.125) && !warned(0.75, 0.06));
}

/// A V-bit goes straight in with Spiral, as it always did; with Ramp, which somebody has to choose, it ramps.
#[test]
fn a_v_bit_pocket_ramps_only_when_ramp_is_chosen() {
    let v = Tool { kind: gcarve_core::document::ToolType::VBit, diameter: 0.5, angle: 60.0, ..mill() };
    let straight_down = |entry| {
        let op = Op { kind: OpType::Pocket, name: "P".into(), depth: 0.1, stepover: 0.4, entry, ramp_length: 1.0, ..Default::default() };
        let r = generate(&op, &v, &[make_rect(1.0, 1.0, 3.0, 3.0)], &board(5.0, 5.0), None);
        r.paths[0].moves.iter().find(|m| m.kind != MoveType::Rapid && m.z.is_some_and(|z| z < 0.0)).unwrap().z == Some(-0.1)
    };
    assert!(straight_down(Entry::Plunge) && straight_down(Entry::Spiral) && !straight_down(Entry::Ramp));
}

/// 224 bits of the database (surfacing, roundover, T-slot) were told to go deeper in one pass than their cutting edge is long.
#[test]
fn a_suggested_pass_is_never_deeper_than_the_cutting_edge() {
    let d = doc(board(12.0, 12.0), vec![], vec![]);
    let step = |cut_length| pipeline::suggest(&d, &Tool { diameter: 1.0, cut_length, ..mill() }).stepdown;
    let free = step(0.0);
    assert!(free > 0.25, "{free}");
    assert_eq!((step(0.25), step(2.0)), (0.25, free));
}
