//! Parts stay inside an offcut's outline and apart, whatever their shape, the turns and the gap (2026-12-26: with no gap
//! they lay inches over a curved offcut's edge). Measured on the real outlines.
#![allow(unused_imports)]
use gcarve_core::geom::{dist_to_segment, pt, point_in_poly, Pt};
use gcarve_core::nest::{nest_shapes_with, NestPart, NestPlacement};
fn laid(p: &NestPart, n: &NestPlacement) -> Vec<Pt> { let (s, c) = n.rotation.sin_cos(); p.outline.iter().map(|q| { let x = if n.mirror { -q.x } else { q.x }; pt(c * x - s * q.y + n.offset.x, s * x + c * q.y + n.offset.y) }).collect() }
fn apart(a: &[Pt], b: &[Pt]) -> f64 {
    let edge = |q: Pt, o: &[Pt]| (0..o.len()).map(|i| dist_to_segment(q, o[i], o[(i + 1) % o.len()])).fold(f64::MAX, f64::min);
    // points along the edges too: long edges can cross with no corner inside
    let dense = |a: &[Pt]| (0..a.len()).flat_map(|i| { let (p, q) = (a[i], a[(i + 1) % a.len()]); let n = ((q.x - p.x).hypot(q.y - p.y) / 0.05).ceil().max(1.0) as usize; (0..n).map(move |k| pt(p.x + (q.x - p.x) * k as f64 / n as f64, p.y + (q.y - p.y) * k as f64 / n as f64)) }).collect::<Vec<_>>();
    let one = |a: &[Pt], b: &[Pt]| dense(a).into_iter().map(|q| { let d = edge(q, b); if point_in_poly(q, b.len(), |i| (b[i].x, b[i].y)) { -d } else { d } }).fold(f64::MAX, f64::min);
    one(a, b).min(one(b, a))
}

fn shape(k: usize, rnd: &mut impl FnMut(f64, f64) -> f64) -> Vec<Pt> {
    let c = |s: f64, m: f64| vec![pt(0., 0.), pt(5. * s, 0.), pt(5. * s, 2.5 * s - m), pt(4. * s, 2.5 * s - m), pt(4. * s, 1. * s), pt(1. * s, 1. * s), pt(1. * s, 4. * s), pt(4. * s, 4. * s), pt(4. * s, 2.5 * s + m), pt(5. * s, 2.5 * s + m), pt(5. * s, 5. * s), pt(0., 5. * s)];
    match k % 7 {
        0 => c(rnd(0.8, 1.6), rnd(0.2, 0.9)),
        1 => { let n = rnd(5.0, 40.0) as usize; let big = rnd(1.0, 4.0); (0..n).map(|i| { let t = i as f64 * std::f64::consts::TAU / n as f64; let r = big * rnd(0.25, 1.0); pt(r * t.cos(), r * t.sin()) }).collect() }
        2 => { let (w, h) = (rnd(0.3, 6.0), rnd(0.3, 6.0)); vec![pt(0., 0.), pt(w, 0.), pt(w, h), pt(0., h)] }
        3 => { let s = rnd(0.5, 2.0); (0..180).map(|i| { let t = i as f64 * std::f64::consts::TAU / 180.0; let r = s * (1.0 + 0.4 * (3.0 * t).sin()); pt(r * t.cos(), r * t.sin()) }).collect() }
        4 => { let n = 4; let mut v = vec![pt(0., 0.), pt(2. * n as f64 - 1., 0.)]; for k in (0..n).rev() { let (x, h) = (2. * k as f64, 1. + rnd(0.5, 2.5)); v.extend([pt(x + 1., h), pt(x, h)]); if k > 0 { v.extend([pt(x, 1.), pt(x - 1., 1.)]); } } v }
        5 => vec![pt(0., 0.), pt(4., 0.), pt(4., 1.), pt(1., 1.), pt(1., 3.), pt(0., 3.)], // the same L again and again
        _ => { let w = rnd(3.0, 9.0); vec![pt(0., 0.), pt(w, 0.), pt(w, 0.05), pt(0., 0.05)] } // a thin strip
    }
}
#[test]
fn parts_stay_inside_an_offcut_and_apart() {
    // SEEDS=12 for a long run, FROM = the first one, ONLY90 = the quick turns only
    let mut worst = f64::MAX; let mut out_of = f64::MAX; let (mut placed, mut n_all, mut filled) = (0, 0, 0.0);
    let cut: Vec<Vec<Pt>> = vec![
        vec![pt(1., 1.), pt(29., 1.), pt(29., 12.), pt(14., 12.), pt(14., 23.), pt(1., 23.)],
        (0..120).map(|i| { let t = i as f64 * std::f64::consts::TAU / 120.0; pt(15. + 13. * t.cos(), 12. + 11. * t.sin() * (1.0 - 0.25 * (2.0 * t).cos())) }).collect(),
        vec![pt(1., 1.), pt(29., 2.), pt(27., 23.), pt(16., 9.), pt(3., 22.)],
    ];
    for seed0 in std::env::var("FROM").map_or(200, |v| v.parse::<u64>().unwrap())..(std::env::var("FROM").map_or(200, |v| v.parse::<u64>().unwrap()) + std::env::var("SEEDS").map_or(1, |v| v.parse::<u64>().unwrap())) {
        let mut seed = seed0;
        let mut rnd = move |lo: f64, hi: f64| { seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407); lo + (hi - lo) * ((seed >> 33) as f64 / (1u64 << 31) as f64) };
        for round in 0..72 {
            let gap = [0.0, 0.1, 0.25, 0.5][round % 4];
            let (rot, mirror) = [(90, false), (45, true), (15, false), (30, true)][round / 4 % 4];
            if std::env::var("ONLY90").is_ok() && rot != 90 { continue; }
            let fence = if round % 3 == 0 { None } else { Some(&cut[round % 5 % 3]) };
            let parts: Vec<NestPart> = (0..12).map(|k| NestPart { outline: shape(k + round, &mut rnd) }).collect();
            let out = nest_shapes_with(&parts, 30.0, 24.0, gap, 0.25, rot, mirror, fence.map(|f| f.as_slice()));
            let l: Vec<Vec<Pt>> = parts.iter().zip(&out).filter(|(_, n)| n.placed).map(|(p, n)| laid(p, n)).collect();
            placed += l.len(); n_all += parts.len();
            filled += l.iter().map(|o| (0..o.len()).map(|k| { let (a, b) = (o[k], o[(k + 1) % o.len()]); (a.x * b.y - b.x * a.y) / 2.0 }).sum::<f64>().abs()).sum::<f64>();
            for i in 0..l.len() {
                for q in &l[i] { assert!(q.x > 0.249 && q.y > 0.249 && q.x < 29.751 && q.y < 23.751); }
                if let Some(f) = fence {
                    let d = (0..f.len()).map(|k| l[i].iter().map(|&q| dist_to_segment(q, f[k], f[(k + 1) % f.len()])).fold(f64::MAX, f64::min)).fold(f64::MAX, f64::min);
                    let inside = l[i].iter().all(|&q| point_in_poly(q, f.len(), |k| (f[k].x, f[k].y)) || (0..f.len()).any(|k| dist_to_segment(q, f[k], f[(k + 1) % f.len()]) < 0.001));
                    // the offcut's corners must not poke into the part either
                    let poke = f.iter().any(|&c| point_in_poly(c, l[i].len(), |k| (l[i][k].x, l[i][k].y)) && (0..l[i].len()).all(|k| dist_to_segment(c, l[i][k], l[i][(k + 1) % l[i].len()]) > 0.001));
                    if !inside || poke { let over = l[i].iter().filter(|&&q| !point_in_poly(q, f.len(), |k| (f[k].x, f[k].y))).map(|&q| (0..f.len()).map(|k| dist_to_segment(q, f[k], f[(k + 1) % f.len()])).fold(f64::MAX, f64::min)).fold(0.0, f64::max);
                        let into = f.iter().filter(|&&c| point_in_poly(c, l[i].len(), |k| (l[i][k].x, l[i][k].y))).map(|&c| (0..l[i].len()).map(|k| dist_to_segment(c, l[i][k], l[i][(k + 1) % l[i].len()])).fold(f64::MAX, f64::min)).fold(0.0, f64::max);
                        eprintln!("OUT seed {seed0} round {round} gap {gap} rot {rot}: over the edge {over:.5}, corner into the part {into:.5}, {} points", l[i].len()); out_of = -1.0; } else { out_of = out_of.min(d - gap / 2.0); }
                }
                for j in 0..i { let d = apart(&l[i], &l[j]) - gap; if d < worst { worst = d; }
                    if d < -0.002 { eprintln!("BAD seed {seed0} round {round} gap {gap} rot {rot}: {d:.3}"); } }
            }
        }
    }
    eprintln!("MORE worst {worst:.5}, to the offcut's edge {out_of:.4}, placed {placed} of {n_all}, area {filled:.0}");
    assert!(worst > -0.002 && out_of > -0.002, "too close or over the offcut's edge: {worst} {out_of}");
    assert!(placed * 100 > n_all * 99, "{placed} of {n_all} placed");
}
