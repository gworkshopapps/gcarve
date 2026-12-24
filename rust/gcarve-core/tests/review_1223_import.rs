//! Code review 2026-12-23: each test is a fault found then in an importer.
use gcarve_core::geom::{bounds, Contour, Rect};

fn all(cs: &[Contour]) -> Rect {
    cs.iter().map(bounds).fold(Rect::default(), |mut r, b| {
        r.add(gcarve_core::geom::pt(b.x0, b.y0));
        r.add(gcarve_core::geom::pt(b.x1, b.y1));
        r
    })
}
fn near(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-3
}

/// A page's content may be split over streams: one graphics state, one path.
#[test]
fn a_pdf_page_in_several_streams_is_one_drawing() {
    let pdf = |streams: &[&str]| -> Vec<u8> {
        let refs: String = (0..streams.len()).map(|k| format!("{} 0 R ", k + 4)).collect();
        let mut s = format!("%PDF-1.4\n1 0 obj\n<</Type/Catalog/Pages 2 0 R>>\nendobj\n2 0 obj\n<</Type/Pages/Kids[3 0 R]/Count 1>>\nendobj\n3 0 obj\n<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents[{refs}]>>\nendobj\n");
        for (k, c) in streams.iter().enumerate() {
            s += &format!("{} 0 obj\n<</Length {}>>\nstream\n{c}\nendstream\nendobj\n", k + 4, c.len());
        }
        s.into_bytes()
    };
    let r = gcarve_core::pdf::import_pdf(&pdf(&["q 0.5 0 0 0.5 0 0 cm", "0 0 144 144 re S Q"]));
    assert!(r.contours.len() == 1 && near(all(&r.contours).w(), 1.0), "{} {}", r.note, all(&r.contours).w());
    let r = gcarve_core::pdf::import_pdf(&pdf(&["0 0 m 72 0 l", "72 72 l h S"]));
    assert!(r.contours.len() == 1 && r.contours[0].closed, "{}", r.note);
}

#[test]
fn an_svg_sized_in_percent_takes_its_viewbox() {
    let svg = |size: &str| format!(r#"<svg xmlns="http://www.w3.org/2000/svg" {size} viewBox="0 0 960 480"><rect width="960" height="480"/></svg>"#);
    let w = |size: &str| all(&gcarve_core::svg::import_svg(&svg(size)).contours).w();
    assert!(near(w(r#"width="100%" height="100%""#), 10.0), "{}", w(r#"width="100%" height="100%""#));
    assert!(near(w(""), 10.0) && near(w(r#"width="5in" height="2.5in""#), 5.0));
}

fn dxf(ents: &str) -> gcarve_core::svg::ImportResult {
    let blocks = "0\nSECTION\n2\nBLOCKS\n0\nBLOCK\n2\nB\n10\n0\n20\n0\n0\nLINE\n10\n0\n20\n0\n11\n1\n21\n0\n0\nENDBLK\n0\nENDSEC\n";
    gcarve_core::dxf::import_dxf(&format!("0\nSECTION\n2\nHEADER\n9\n$INSUNITS\n70\n1\n0\nENDSEC\n{blocks}0\nSECTION\n2\nENTITIES\n{ents}0\nENDSEC\n0\nEOF\n"))
}

/// Drawn from behind (extrusion -Z): lines, ellipses and splines are in the drawing's own axes, circles and blocks are not.
#[test]
fn a_dxf_part_drawn_from_behind_stays_together() {
    let b = |e: &str| all(&dxf(e).contours);
    let r = b("0\nLINE\n10\n5\n20\n1\n11\n7\n21\n1\n230\n-1\n");
    assert!(near(r.x0, 5.0) && near(r.x1, 7.0), "line {} {}", r.x0, r.x1);
    let r = b("0\nELLIPSE\n10\n5\n20\n5\n11\n2\n21\n0\n40\n0.5\n230\n-1\n");
    assert!(near(r.x0, 3.0) && near(r.x1, 7.0) && near(r.y0, 4.0), "ellipse {} {}", r.x0, r.x1);
    // the quarter from 0 to 90 degrees runs clockwise: below its centre
    let r = b("0\nELLIPSE\n10\n5\n20\n5\n11\n2\n21\n0\n40\n0.5\n41\n0\n42\n1.5707963\n230\n-1\n");
    assert!(near(r.y0, 4.0) && near(r.y1, 5.0) && near(r.x0, 5.0), "arc {} {}", r.y0, r.y1);
    let r = b("0\nCIRCLE\n10\n5\n20\n5\n40\n1\n230\n-1\n");
    assert!(near(r.x0, -6.0), "circle {}", r.x0);
    let r = b("0\nINSERT\n2\nB\n10\n5\n20\n0\n230\n-1\n");
    assert!(near(r.x0, -6.0) && near(r.x1, -5.0), "block {} {}", r.x0, r.x1);
}

#[test]
fn a_dxfs_paper_layout_is_left_out() {
    let model = "0\nLINE\n10\n0\n20\n0\n11\n1\n21\n0\n";
    let paper = "0\nPOLYLINE\n67\n1\n70\n1\n0\nVERTEX\n10\n0\n20\n0\n0\nVERTEX\n10\n11\n20\n0\n0\nVERTEX\n10\n11\n20\n8\n0\nSEQEND\n0\nLINE\n67\n1\n10\n0\n20\n1\n11\n9\n21\n1\n";
    let r = dxf(&format!("{paper}{model}"));
    assert_eq!(r.contours.len(), 1, "{}", r.note);
    assert!(near(all(&r.contours).w(), 1.0) && r.note.contains("2 of the paper layout"), "{}", r.note);
    assert_eq!(dxf(paper).contours.len(), 2, "a drawing made on the layout only still opens");
}
