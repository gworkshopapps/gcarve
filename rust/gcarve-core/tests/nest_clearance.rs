//! Nested parts keep their distance, measured on the real outlines, not on the simplified ones the nester works with
//! (2026-12-26, when it got fast): parts too close are cut into each other.
use gcarve_core::geom::{dist_to_segment, pt, Pt};
use gcarve_core::nest::{nest_shapes_with, NestPart, NestPlacement};

fn laid(p: &NestPart, n: &NestPlacement) -> Vec<Pt> {
    let (s, c) = n.rotation.sin_cos();
    p.outline.iter().map(|q| { let x = if n.mirror { -q.x } else { q.x }; pt(c * x - s * q.y + n.offset.x, s * x + c * q.y + n.offset.y) }).collect()
}
fn inside(q: Pt, o: &[Pt]) -> bool {
    gcarve_core::geom::point_in_poly(q, o.len(), |i| (o[i].x, o[i].y))
}
/// distance between two outlines; negative = one reaches into the other, by how much
fn apart(a: &[Pt], b: &[Pt]) -> f64 {
    let edge = |q: Pt, o: &[Pt]| (0..o.len()).map(|i| dist_to_segment(q, o[i], o[(i + 1) % o.len()])).fold(f64::MAX, f64::min);
    let one = |a: &[Pt], b: &[Pt]| a.iter().map(|&q| if inside(q, b) { -edge(q, b) } else { edge(q, b) }).fold(f64::MAX, f64::min);
    one(a, b).min(one(b, a))
}
/// closed curve r(t) with `n` points
fn curve(n: usize, r: impl Fn(f64) -> f64) -> NestPart {
    NestPart { outline: (0..n).map(|k| { let t = k as f64 * std::f64::consts::TAU / n as f64; pt(r(t) * t.cos(), r(t) * t.sin()) }).collect() }
}

#[test]
fn dense_curved_parts_keep_the_gap() {
    let shapes: Vec<(&str, NestPart)> = vec![
        ("circle", curve(240, |_| 1.8)),
        ("flower", curve(400, |t| 1.6 + 0.5 * (5.0 * t).sin())),
        ("fine teeth", curve(1200, |t| 2.0 + 0.04 * (60.0 * t).sin())), // more detail than the outline may keep
        ("kidney", curve(300, |t| 1.5 + 0.6 * t.cos() + 0.3 * (2.0 * t).sin())),
        ("long", NestPart { outline: (0..400).map(|k| { let t = k as f64 * std::f64::consts::TAU / 400.0; pt(9.0 * t.cos(), 0.8 * t.sin() + 0.4 * (3.0 * t).cos()) }).collect() }),
        ("tiny", curve(120, |t| 0.3 + 0.05 * (4.0 * t).cos())),
    ];
    let mut bad = Vec::new();
    for gap in [0.0, 0.25] {
        for (rot, mirror) in [(90, false), (45, true)] {
            let mut sets: Vec<(String, Vec<NestPart>)> = shapes.iter().map(|(n, p)| (n.to_string(), vec![p.clone(); 7])).collect();
            sets.push(("mixed".into(), shapes.iter().cycle().take(14).map(|(_, p)| p.clone()).collect()));
            for (name, parts) in sets {
                let out = nest_shapes_with(&parts, 40.0, 30.0, gap, 0.25, rot, mirror, None);
                let all: Vec<Vec<Pt>> = parts.iter().zip(&out).filter(|(_, n)| n.placed).map(|(p, n)| laid(p, n)).collect();
                assert!(all.len() >= 5, "{name}: only {} placed", all.len());
                let edge = all.iter().flatten().map(|q| q.x.min(q.y).min(40.0 - q.x).min(30.0 - q.y)).fold(f64::MAX, f64::min);
                let near = (0..all.len()).flat_map(|i| (0..i).map(move |j| (i, j))).map(|(i, j)| apart(&all[i], &all[j])).fold(f64::MAX, f64::min);
                // 0.002 in: what flattening a curve gives away as well
                if near < gap - 0.002 || edge < 0.25 + gap / 2.0 - 0.002 {
                    bad.push(format!("gap {gap} rot {rot} {name}: nearest {near:.4}, edge {edge:.4}"));
                }
            }
        }
    }
    assert!(bad.is_empty(), "{} of them too close:\n{}", bad.len(), bad.join("\n"));
}
