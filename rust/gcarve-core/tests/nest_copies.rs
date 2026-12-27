//! Copies of a part hook into each other (GBurn ticket #515: pairs of eighth notes, laid in rows by their boxes), and
//! whatever is nested so keeps the gap, measured on the real outlines.
use gcarve_core::geom::{dist_to_segment, flatten, make_polyline, point_in_poly, pt, Pt};
use gcarve_core::nest::{nest_shapes_with, NestPart, NestPlacement, Nester};
use gcarve_core::vecops::{boolean_op, BoolOp};

fn laid(p: &NestPart, n: &NestPlacement) -> Vec<Pt> {
    let (s, c) = n.rotation.sin_cos();
    p.outline.iter().map(|q| { let x = if n.mirror { -q.x } else { q.x }; pt(c * x - s * q.y + n.offset.x, s * x + c * q.y + n.offset.y) }).collect()
}
/// between two outlines, 0 = they touch or overlap
fn apart(a: &[Pt], b: &[Pt]) -> f64 {
    let side = |s: Pt, e: Pt, q: Pt| (e.x - s.x) * (q.y - s.y) - (e.y - s.y) * (q.x - s.x);
    let inside = |q: Pt, v: &[Pt]| point_in_poly(q, v.len(), |k| (v[k].x, v[k].y));
    let mut d = if inside(a[0], b) || inside(b[0], a) { 0.0 } else { f64::MAX };
    for i in 0..a.len() {
        let (p, q) = (a[i], a[(i + 1) % a.len()]);
        for k in 0..b.len() {
            let (u, v) = (b[k], b[(k + 1) % b.len()]);
            if side(p, q, u) * side(p, q, v) < 0.0 && side(u, v, p) * side(u, v, q) < 0.0 {
                return 0.0;
            }
            d = d.min(dist_to_segment(p, u, v)).min(dist_to_segment(u, p, q));
        }
    }
    d
}
/// the area two outlines have in common
fn shared(a: &[Pt], b: &[Pt]) -> f64 {
    let area = |p: Vec<Pt>| (0..p.len()).map(|k| (p[k], p[(k + 1) % p.len()])).map(|(u, v)| u.x * v.y - v.x * u.y).sum::<f64>() / 2.0;
    boolean_op(BoolOp::Intersect, &[make_polyline(a, true)], &[make_polyline(b, true)]).iter().map(|c| area(flatten(c, 0.001))).sum::<f64>().abs()
}
/// a pair of eighth notes, 76 x 66 mm
fn note() -> Vec<Pt> {
    let mut v = vec![pt(0.0, 0.0), pt(6.5, -49.4)];
    let from = 180.0 - (5.3f64 / 11.3).asin().to_degrees();
    let head = |v: &mut Vec<Pt>, cx: f64, cy: f64| (0..=40).for_each(|k| { let a = (from + (450.0 - from) * k as f64 / 40.0).to_radians(); v.push(pt(cx + 11.3 * a.cos(), cy + 11.3 * a.sin())) });
    head(&mut v, 64.8, -54.7);
    v.extend([pt(18.6, -43.4), pt(12.1, -6.0)]);
    head(&mut v, 59.9, -11.3);
    v
}
fn turned(o: &[Pt], a: f64, x: f64) -> NestPart {
    let (s, c) = a.sin_cos();
    NestPart { outline: o.iter().map(|q| pt(c * q.x - s * q.y + x, s * q.x + c * q.y)).collect() }
}

#[test]
fn notes_hook_into_each_other() {
    // as they come in from another program: some turned half or a quarter round
    let parts: Vec<NestPart> = (0..60).map(|k| turned(&note(), [0.0, 180.0, 0.0, 90.0][k % 4] * std::f64::consts::PI / 180.0, 100.0 * k as f64)).collect();
    let mut n = Nester::new(&parts, 406.0, 406.0, 3.0, 3.0, 90, false, None);
    let mut seen = 0;
    while !n.step() {
        let (done, all) = n.progress();
        assert!(done >= seen && done <= all, "the bar only goes on");
        seen = done;
    }
    let l: Vec<Vec<Pt>> = parts.iter().zip(n.placements()).filter(|(_, p)| p.placed).map(|(p, q)| laid(p, q)).collect();
    assert!(l.len() >= 38, "{} on a sheet (one by one it was 29)", l.len());
    for (i, a) in l.iter().enumerate() {
        assert!(a.iter().all(|q| q.x > 2.999 && q.y > 2.999 && q.x < 403.001 && q.y < 403.001));
        assert!(l[..i].iter().all(|b| apart(a, b) > 2.999));
    }
    // the rest goes on the next sheet, nothing twice
    let first = n.placements().to_vec();
    n.next_sheet();
    while !n.step() {}
    assert!(n.placements().iter().zip(&first).all(|(b, a)| a.placed != b.placed), "every part once");
}

#[test]
fn copies_of_anything_keep_the_gap() {
    // SEEDS=20 FROM=1 for a long run
    let env = |k: &str, d: u64| std::env::var(k).map_or(d, |v| v.parse().unwrap());
    let fence: Vec<Pt> = vec![pt(1., 1.), pt(39., 2.), pt(36., 31.), pt(22., 14.), pt(3., 30.)];
    let (mut worst, mut placed, mut all) = (f64::MAX, 0, 0);
    for seed0 in env("FROM", 1)..env("FROM", 1) + env("SEEDS", 1) {
        let mut seed = seed0 * 7919;
        let mut rnd = move |lo: f64, hi: f64| { seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407); lo + (hi - lo) * ((seed >> 33) as f64 / (1u64 << 31) as f64) };
        for round in 0..48 {
            let (gap, (rot, mirror)) = ([0.0, 0.1, 0.25, 0.5][round % 4], [(90, false), (45, true), (15, false), (0, false)][round / 4 % 4]);
            let cut = (round % 5 == 4).then_some(fence.as_slice());
            let mut kinds: Vec<Vec<Pt>> = Vec::new();
            for k in 0..3 {
                let s = rnd(0.7, 1.4);
                kinds.push(match (k + round) % 6 {
                    0 => note().iter().map(|q| pt(q.x * 0.09 * s, q.y * 0.09 * s)).collect(),
                    1 => [(0., 0.), (5., 0.), (5., 1.6), (4., 1.6), (4., 1.), (1., 1.), (1., 4.), (4., 4.), (4., 3.4), (5., 3.4), (5., 5.), (0., 5.)].iter().map(|&(x, y)| pt(x * s, y * s)).collect(),
                    2 => [(0., 0.), (5., 0.), (5., 1.), (1., 1.), (1., 4.), (0., 4.)].iter().map(|&(x, y)| pt(x * s, y * s)).collect(),
                    3 => (0..60).map(|i| { let t = i as f64 * std::f64::consts::TAU / 60.0; let r = 2.0 * s * (1.0 + 0.35 * (3.0 * t).sin()); pt(r * t.cos(), r * t.sin()) }).collect(),
                    4 => { let n = rnd(5.0, 16.0) as usize; (0..n).map(|i| { let t = i as f64 * std::f64::consts::TAU / n as f64; let r = 3.0 * s * rnd(0.3, 1.0); pt(r * t.cos(), r * t.sin()) }).collect() }
                    _ => [(0., 0.), (6., 0.), (0., 3.)].iter().map(|&(x, y)| pt(x * s, y * s)).collect(),
                });
            }
            let parts: Vec<NestPart> = (0..21).map(|k| turned(&kinds[k * k % 3], if round % 2 == 0 { 0.0 } else { (rnd(0.0, 4.0).floor() * 90.0f64).to_radians() }, rnd(-50.0, 50.0))).collect();
            let out = nest_shapes_with(&parts, 40.0, 32.0, gap, 0.25, rot, mirror, cut);
            let l: Vec<Vec<Pt>> = parts.iter().zip(&out).filter(|(_, n)| n.placed).map(|(p, n)| laid(p, n)).collect();
            (placed, all) = (placed + l.len(), all + parts.len());
            for (i, a) in l.iter().enumerate() {
                assert!(a.iter().all(|q| q.x > 0.249 && q.y > 0.249 && q.x < 39.751 && q.y < 31.751), "seed {seed0} round {round}: over the edge");
                if let Some(f) = cut {
                    assert!(a.iter().all(|&q| point_in_poly(q, f.len(), |k| (f[k].x, f[k].y)) || (0..f.len()).any(|k| dist_to_segment(q, f[k], f[(k + 1) % f.len()]) < 0.002)), "seed {seed0} round {round}: over the offcut's edge");
                }
                for b in &l[..i] {
                    // (with no gap they may touch, but share no area)
                    let d = if gap > 0.0 { apart(a, b) - gap } else { -0.1 * shared(a, b) };
                    worst = worst.min(d);
                    assert!(d > -0.002, "seed {seed0} round {round}, gap {gap}, turns of {rot}, mirror {mirror}: {d} too near");
                }
            }
        }
    }
    println!("COPIES worst {worst:.5}, {placed} of {all} placed");
}
