use gcarve_core::geom::{dist_to_segment, pt, point_in_poly, Pt};
use gcarve_core::nest::{nest_shapes_with, NestPart, NestPlacement, Nester};
fn laid(p: &NestPart, n: &NestPlacement) -> Vec<Pt> { let (s, c) = n.rotation.sin_cos(); p.outline.iter().map(|q| { let x = if n.mirror { -q.x } else { q.x }; pt(c * x - s * q.y + n.offset.x, s * x + c * q.y + n.offset.y) }).collect() }
fn apart(a: &[Pt], b: &[Pt]) -> f64 {
    let edge = |q: Pt, o: &[Pt]| (0..o.len()).map(|i| dist_to_segment(q, o[i], o[(i + 1) % o.len()])).fold(f64::MAX, f64::min);
    // points along the edges too: long edges can cross with no corner inside
    let dense = |a: &[Pt]| (0..a.len()).flat_map(|i| { let (p, q) = (a[i], a[(i + 1) % a.len()]); let n = ((q.x - p.x).hypot(q.y - p.y) / 0.05).ceil().max(1.0) as usize; (0..n).map(move |k| pt(p.x + (q.x - p.x) * k as f64 / n as f64, p.y + (q.y - p.y) * k as f64 / n as f64)) }).collect::<Vec<_>>();
    let one = |a: &[Pt], b: &[Pt]| dense(a).into_iter().map(|q| { let d = edge(q, b); if point_in_poly(q, b.len(), |i| (b[i].x, b[i].y)) { -d } else { d } }).fold(f64::MAX, f64::min);
    one(a, b).min(one(b, a))
}
#[test]
fn hard_shapes_keep_the_gap() {
    let mut seed = 5u64;
    let mut rnd = move |lo: f64, hi: f64| { seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407); lo + (hi - lo) * ((seed >> 33) as f64 / (1u64 << 31) as f64) };
    let c = |s: f64, m: f64| vec![pt(0., 0.), pt(5. * s, 0.), pt(5. * s, 2.5 * s - m), pt(4. * s, 2.5 * s - m), pt(4. * s, 1. * s), pt(1. * s, 1. * s), pt(1. * s, 4. * s), pt(4. * s, 4. * s), pt(4. * s, 2.5 * s + m), pt(5. * s, 2.5 * s + m), pt(5. * s, 5. * s), pt(0., 5. * s)];
    let (mut worst, mut placed, mut all_n) = (f64::MAX, 0, 0);
    for round in 0..96 {
        let gap = [0.0, 0.125, 0.25, 0.5][round % 4];
        let parts: Vec<NestPart> = (0..10).map(|k| NestPart { outline: match k % 5 {
            0 => c(rnd(0.8, 1.6), rnd(0.2, 0.9)),
            1 => { let n = rnd(5.0, 40.0) as usize; let big = rnd(1.0, 4.0); (0..n).map(|i| { let t = i as f64 * std::f64::consts::TAU / n as f64; let r = big * rnd(0.25, 1.0); pt(r * t.cos(), r * t.sin()) }).collect() }
            2 => { let (w, h) = (rnd(0.3, 6.0), rnd(0.3, 6.0)); vec![pt(0., 0.), pt(w, 0.), pt(w, h), pt(0., h)] }
            3 => { let s = rnd(0.5, 2.0); (0..180).map(|i| { let t = i as f64 * std::f64::consts::TAU / 180.0; let r = s * (1.0 + 0.4 * (3.0 * t).sin()); pt(r * t.cos(), r * t.sin()) }).collect() }
            _ => { let n = 4; let mut v = vec![pt(0., 0.), pt(2. * n as f64 - 1., 0.)]; for k in (0..n).rev() { let (x, h) = (2. * k as f64, 1. + rnd(0.5, 2.5)); v.extend([pt(x + 1., h), pt(x, h)]); if k > 0 { v.extend([pt(x, 1.), pt(x - 1., 1.)]); } } v }
        } }).collect();
        let (rot, mirror) = [(90, true), (45, false), (15, false), (45, true)][round / 4 % 4];
        let out = nest_shapes_with(&parts, 30.0, 24.0, gap, 0.25, rot, mirror, None);
        let l: Vec<Vec<Pt>> = parts.iter().zip(&out).filter(|(_, n)| n.placed).map(|(p, n)| laid(p, n)).collect();
        placed += l.len(); all_n += parts.len();
        let who: Vec<usize> = (0..parts.len()).filter(|&i| out[i].placed).collect();
        for i in 0..l.len() { for j in 0..i { let d = apart(&l[i], &l[j]) - gap;
            if d < -0.01 {
                eprintln!("BAD round {round} gap {gap} rot {rot} mirror {mirror}: kinds {} and {}, points {} and {}, {d:.3}", who[i] % 5, who[j] % 5, l[i].len(), l[j].len());
                // the two alone
                let two = [parts[who[i]].clone(), parts[who[j]].clone()];
                for (r, m) in [(0, false), (90, false), (45, true)] {
                    let o = nest_shapes_with(&two, 30.0, 24.0, gap, 0.25, r, m, None);
                    let a = apart(&laid(&two[0], &o[0]), &laid(&two[1], &o[1])) - gap;
                    if a < -0.01 && l[i].len() + l[j].len() < 40 { eprintln!("ALONE rot {r} mirror {m} gap {gap}: {a:.3}\nA {:?}\nB {:?}", two[0].outline.iter().map(|q| (q.x, q.y)).collect::<Vec<_>>(), two[1].outline.iter().map(|q| (q.x, q.y)).collect::<Vec<_>>()); }
                }
            }
            if d < worst { worst = d; eprintln!("round {round} gap {gap} rot {rot}: {:.5} beyond the gap", d); } } }
    }
    eprintln!("HARD worst {worst:.5}, placed {placed} of {all_n}");
    assert!(worst > -0.002);
}
#[test]
fn thin_and_flat_parts_are_placed() {
    let line = |x: f64, y: f64| NestPart { outline: vec![pt(0., 0.), pt(x, 0.), pt(x, y), pt(0., y)] };
    for gap in [0.0, 0.25] {
        let out = nest_shapes_with(&[line(5.0, 0.0), line(0.0, 4.0), line(3.0, 0.0004), line(2.0, 2.0)], 20.0, 20.0, gap, 0.25, 90, false, None);
assert!(out.iter().all(|p| p.placed), "gap {gap}: {out:?}");
    }
}
#[test]
fn time_different_parts() {
    for (rot, mirror) in [(90, false), (45, false), (15, false), (15, true)] { for n in [10, 20, 40] {
        let parts: Vec<NestPart> = (0..n).map(|i| NestPart { outline: (0..200).map(|k| { let t = k as f64 * std::f64::consts::TAU / 200.0; let r = 1.4 + 0.02 * i as f64 + 0.35 * (t * (2 + i % 5) as f64 + i as f64).sin(); pt(r * t.cos(), r * t.sin()) }).collect() }).collect();
        let t = std::time::Instant::now(); let mut ne = Nester::new(&parts, 48.0, 48.0, 0.25, 0.25, rot, mirror, None); let mut l = 0.0f64;
        loop { let s = std::time::Instant::now(); let d = ne.step(); l = l.max(s.elapsed().as_secs_f64()); if d { break } }
        eprintln!("DIFF n={n} rot={rot} mirror={mirror}: {:.2} s, longest {:.0} ms", t.elapsed().as_secs_f64(), l * 1e3);
    } }
}
