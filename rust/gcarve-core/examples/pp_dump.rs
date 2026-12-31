//! every .pp of a folder through one job, one file each: pp_dump <folder> <out>
use gcarve_core::job::{Job, Move, MoveType, Toolpath};
use gcarve_core::postdef::{post_from_vectric_pp, post_jobs, post_library};
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let arc = |x: f64, y: f64, i: f64, j: f64| Move { kind: MoveType::ArcCcw, x: Some(x), y: Some(y), z: None, i, j };
    let go = |x: f64, y: f64| Move::linear(Some(x), Some(y), None);
    let path = |n: &str, dy: f64, a: f64, b: f64| Toolpath { name: n.into(), feed_xy: a, feed_z: b, moves: vec![Move::rapid(Some(0.5), Some(dy), Some(0.2)), Move::linear(None, None, Some(-0.4)), go(1.5, dy), arc(2.5, dy + 1.0, 0.0, 1.0), go(2.5, dy + 3.0), arc(1.5, dy + 4.0, -1.0, 0.0), arc(0.5, dy + 3.0, 0.0, -1.0), Move::linear(None, None, Some(-0.6)), go(0.5, dy + 4.0), Move::rapid(None, None, Some(0.2)), Move::rapid(Some(4.0), Some(dy), None), Move::linear(None, None, Some(-0.1)), go(5.0, dy + 1.0), Move::rapid(None, None, Some(0.2))], ..Default::default() };
    let jobs = [Job { filename: "check".into(), tool: "End Mill (0.25 inch)".into(), rpm: 12000, toolpaths: vec![path("One", 0.0, 100.0, 50.0), path("Two", 6.0, 40.0, 20.0)], safe_z: 0.8, board: [12.0, 12.0, 0.75], ..Default::default() }, Job { filename: "check2".into(), tool: "V-Bit (90 deg)".into(), rpm: 9000, toolpaths: vec![path("Three", 1.0, 60.0, 30.0)], safe_z: 0.8, board: [12.0, 12.0, 0.75], ..Default::default() }];
    std::fs::create_dir_all(&a[2]).unwrap();
    let strip = |t: String| t; 
    let write = |n: &str, r: Result<gcarve_core::postdef::PostDef, String>| {
        let t = match r { Ok(d) => post_jobs(&jobs, &d).into_iter().map(|f| f.text).collect::<Vec<_>>().join("\n=====\n"), Err(e) => format!("REFUSED {e}") };
        std::fs::write(format!("{}/{}.txt", a[2], n.replace('/', "_")), strip(t)).unwrap();
    };
    for e in std::fs::read_dir(&a[1]).unwrap().flatten().filter(|e| e.path().extension().is_some_and(|x| x == "pp")) {
        let text: String = std::fs::read(e.path()).unwrap().iter().map(|&b| b as char).collect();
        write(&e.path().file_stem().unwrap().to_string_lossy(), post_from_vectric_pp(&text));
    }
    for d in post_library() { let n = format!("builtin-{}", d.id); write(&n, Ok(d.clone())); }
}
