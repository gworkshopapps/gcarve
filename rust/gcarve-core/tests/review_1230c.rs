//! From GBurn's review of 2026-12-30: drill files, layer names in other scripts, damaged files.
use gcarve_core::dxf::{export_dxf, import_dxf};
use gcarve_core::geom::{bounds, make_rect};
use gcarve_core::gerber::{import_excellon, import_gerber};
use gcarve_core::lbrn::import_lbrn;
use gcarve_core::svg::{export_svg, import_svg};

/// "INCH,LZ": the digits are read from the left, the point after two of them, whether 2:4 or Altium's 2:5 follows.
#[test]
fn drill_holes_land_where_the_file_says() {
    let at = |head: &str, xy: &str| {
        let r = import_excellon(&format!("M48\n{head}\nT01C0.04\n%\nT01\n{xy}\nM30\n"));
        let b = bounds(&r.contours[0]);
        ((b.x0 + b.x1) / 2.0, (b.y0 + b.y1) / 2.0)
    };
    let near = |a: (f64, f64), b: (f64, f64)| assert!((a.0 - b.0).abs() < 1e-3 && (a.1 - b.1).abs() < 1e-3, "{a:?} {b:?}");
    near(at("INCH,LZ", "X0123456Y0100000"), (1.23456, 1.0)); // 2:5
    near(at("INCH,LZ", "X012345Y01"), (1.2345, 1.0)); // 2:4, trailing zeros left out
    near(at("INCH,TZ", "X12345Y10000"), (1.2345, 1.0)); // from the right
    near(at("METRIC,LZ", "X0254Y02540"), (1.0, 1.0)); // 3:3
    near(at("METRIC,LZ,0000.00", "X00254Y002540"), (1.0, 1.0)); // the format says where the point is
    near(at(";FILE_FORMAT=2:5\nINCH,TZ", "X0123456Y0100000"), (1.23456, 1.0)); // Altium says it in a comment
    near(at(";FILE_FORMAT=4:4\nMETRIC,LZ", "X00254Y00254"), (1.0, 1.0));
    near(at("METRIC,TZ", "X025400Y-25400"), (1.0, -1.0));
}

#[test]
fn layers_with_names_in_other_scripts_stay_apart() {
    let (a, b) = (make_rect(0.0, 0.0, 1.0, 1.0), make_rect(2.0, 0.0, 3.0, 1.0));
    let items = [(&a, "切割"), (&b, "雕刻"), (&a, "Cut out"), (&b, "Cut-out"), (&a, "Cut_out")];
    let r = import_svg(&export_svg(&[(&a, "Cut"), (&b, "cut"), (&a, "切割")], 4.0, 2.0));
    assert_eq!(r.layers, ["Cut", "cut", "切割"], "SVG tells capitals apart");
    for (kind, r) in [("svg", import_svg(&export_svg(&items, 4.0, 2.0))), ("dxf", import_dxf(&export_dxf(&items)))] {
        let mut l = r.layers.clone();
        assert_eq!(l.len(), 5, "{kind}");
        l.sort();
        l.dedup();
        assert_eq!(l.len(), 5, "{kind}: {:?}", r.layers);
    }
}

#[test]
fn an_outline_pad_keeps_all_its_corners() {
    let r = import_gerber("%FSLAX24Y24*%\n%MOIN*%\n%AMTRI*4,1,3,0,0,1,0,0,1,0,0,0*%\n%ADD10TRI*%\nD10*\nX0Y0D03*\nM02*\n");
    let b = bounds(r.contours.first().expect("the pad is gone"));
    assert!((b.x1 - b.x0 - 1.0).abs() < 1e-6 && (b.y1 - b.y0 - 1.0).abs() < 1e-6);
}

#[test]
fn a_damaged_file_ends_nothing_and_brings_no_endless_shape() {
    for m in ["4,1,1000000000000000000,0,0,1,0,1,1,0", "5,1,1000000000000000000,0,0,2,0"] {
        import_gerber(&format!("%FSLAX46Y46*%\n%MOMM*%\n%AMBAD*{m}*%\n%ADD10BAD*%\nD10*\nX0Y0D03*\nM02*\n"));
    }
    let l = |v: &str| import_lbrn(&format!("<LightBurnProject><Shape Type=\"Path\" CutIndex=\"0\"><XForm>1 0 0 1 0 0</XForm><VertList>{v}</VertList><PrimList>L0 1L1 2L2 0</PrimList></Shape></LightBurnProject>"));
    for v in ["V0 0c0x1c1x1V10 0c0x1c1x1V10 10c0x1c1x1", "V0 0c\u{FFFD}x1V10\u{FFFD} 0c0x1c1x1V10 10c0x1c1x1", "V0 0c0\u{FFFD}V1e999 0c0x1c1x1V10 10c0x1c1x1"] {
        assert!(l(v).contours.iter().flat_map(|c| &c.nodes).all(|n| n.p.x.abs() < 1e6 && n.p.y.abs() < 1e6), "{v}");
    }
    let r = import_svg("<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"4in\" height=\"2in\" viewBox=\"0 0 4 2\"><path d=\"M0 0 L1e999 0 L1 1 Z\"/><path d=\"M0 0 L1 0 L1 1 Z\"/></svg>");
    assert_eq!((r.contours.len(), r.layers.len()), (1, 1));
}
