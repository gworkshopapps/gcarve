//! The online app's limit on moves (`cam::MOVE_LIMIT`; a browser tab has 4 GB). Its own file: the limit is one per program.
use gcarve_core::cam::{MOVE_LIMIT, TOO_MANY};
use gcarve_core::document::{Document, Op, OpType, Relief, Tool, ToolType};
use gcarve_core::geom::make_rect;
use gcarve_core::pipeline;
use std::sync::atomic::Ordering::Relaxed;

#[test]
fn a_toolpath_too_big_for_the_browser_is_left_out_with_a_word_and_export_says_so() {
    let mut d = Document::default();
    let id = d.add(make_rect(1.0, 1.0, 23.0, 23.0), None);
    d.tools.push(Tool { name: "Ball".into(), kind: ToolType::BallNose, diameter: 0.125, ..Default::default() });
    let ball = d.tools.len() as i32 - 1;
    let v = d.tools.iter().position(|t| t.kind == ToolType::VBit).unwrap() as i32;
    let (nx, ny) = (200, 200);
    let height = (0..nx * ny).map(|i| 0.5 + 0.5 * ((i % nx) as f32 * 0.2).sin() * ((i / nx) as f32 * 0.2).cos()).collect();
    d.reliefs.push(Relief { id: 1, name: "m".into(), x: 1.0, y: 1.0, w: 20.0, h: 20.0, depth: 0.4, nx, ny, height, ..Default::default() });
    let relief = |name: &str| Op { kind: OpType::Relief, name: name.into(), relief: 1, tool: ball, stepover: 0.1, ..Default::default() };
    d.ops = vec![
        Op { kind: OpType::Pocket, name: "small".into(), shape_ids: vec![id], depth: 0.2, ..Default::default() },
        relief("rows"),
        Op { relief_way: 2, ..relief("laps") },
        Op { kind: OpType::Texture, name: "texture".into(), shape_ids: vec![id], tool: ball, depth: 0.05, ramp_length: 0.5, stepover: 0.5, ..Default::default() },
        Op { kind: OpType::Photo, name: "photo".into(), shape_ids: vec![id], tool: v, depth: 0.05, photo: gcarve_core::photo::b64_encode(&(0..100 * 100).map(|i| (i % 251) as u8).collect::<Vec<_>>()), photo_w: 100, photo_h: 100, ..Default::default() },
        Op { array_rows: 100_000, array_cols: 100_000, array_dx: 0.01, array_dy: 0.01, ..Op { kind: OpType::Profile, name: "array".into(), shape_ids: vec![id], depth: 0.2, ..Default::default() } },
    ];
    d.ops[5].array_rows = 1; // (no limit first: the array would be 250,000 copies)
    d.ops[5].array_cols = 1;
    d.sync_sheet();
    let len = |g: &pipeline::Generated, i: usize| g.paths[i].iter().map(|t| t.moves.len()).sum::<usize>();
    let free = pipeline::regenerate(&d);
    let biggest = (1..5).map(|i| len(&free, i)).min().unwrap();
    assert!(biggest > 20_000 && len(&free, 0) < 5_000 && !free.warnings.iter().any(|w| w.contains(TOO_MANY)), "{biggest}");

    MOVE_LIMIT.store(10_000, Relaxed);
    (d.ops[5].array_rows, d.ops[5].array_cols) = (100_000, 100_000);
    let g = pipeline::regenerate(&d);
    assert_eq!(len(&g, 0), len(&free, 0), "the small one is as before");
    for i in 1..6 {
        let said = g.warnings.iter().filter(|w| w.starts_with(&format!("{}: {TOO_MANY}", d.ops[i].name))).count();
        assert!(len(&g, i) == 0 && said == 1, "{}: {} moves, {:?}", d.ops[i].name, len(&g, i), g.warnings);
    }
    assert!(g.minutes.iter().all(|m| m.is_sign_positive()), "no time of -0 minutes");
    // no job goes out with a toolpath silently missing
    let r = pipeline::export(&d, &g, "p", "t", 0.0, gcarve_core::find_post("grbl-in").unwrap());
    assert_eq!(r.safety.iter().filter(|s| s.contains(TOO_MANY)).count(), 5, "{:?}", r.safety);

    // each small enough, together too many: the last ones are left out, also when they are worked out one by one
    MOVE_LIMIT.store(len(&free, 1) + 1000, Relaxed);
    d.ops = vec![relief("a"), relief("b"), relief("c")];
    let all = pipeline::regenerate(&d);
    assert!(len(&all, 0) > 0 && len(&all, 1) == 0 && len(&all, 2) == 0, "{:?}", all.warnings);
    assert!(len(&pipeline::regenerate_beside(&d, &|i| i == 1, 0), 1) > 0 && len(&pipeline::regenerate_beside(&d, &|i| i == 1, len(&all, 0)), 1) == 0);
}
