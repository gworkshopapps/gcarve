//! Second review before 1.0 (2026-12-25): warnings that were not given, numbers taken from a file unread.
use gcarve_core::document::{Document, MachineLimits, Op, OpType, Tool};
use gcarve_core::geom::make_rect;
use gcarve_core::{gimport, pipeline, project};

fn doc() -> Document {
    let mut d = Document::default();
    d.tools = vec![Tool { name: "V".into(), diameter: 0.25, rpm: 10000, feed_xy: 60.0, feed_z: 20.0, ..Default::default() }, Tool { name: "Clearing".into(), diameter: 0.25, rpm: 24000, feed_xy: 60.0, feed_z: 20.0, ..Default::default() }];
    let id = d.add(make_rect(2.0, 2.0, 10.0, 10.0), None);
    d.ops.push(Op { kind: OpType::Profile, name: "Cut".into(), shape_ids: vec![id], tool: 0, depth: 0.1, ..Default::default() });
    d
}

/// Clamps the layer says are 2 in tall: the bit crosses them at safe Z (0.8 in) and nothing was said.
#[test]
fn a_clamp_taller_than_safe_z_is_in_the_way_of_a_lifted_bit() {
    let mut d = doc();
    d.material.retract_z = d.material.safe_z;
    let far = d.add(make_rect(20.0, 2.0, 24.0, 10.0), None);
    d.ops[0].shape_ids.push(far);
    let l = d.layer_named("Clamps");
    d.layers[l as usize].keep_out = true;
    d.add(make_rect(14.0, 0.0, 16.0, 20.0), Some(l)); // between the two parts
    let said = |d: &Document| pipeline::keep_out_issues(d, &d.tools, &pipeline::regenerate(d).paths).iter().any(|i| i.contains("Clamps"));
    assert!(!said(&d), "no height given: over it at safe Z is fine");
    d.layers[l as usize].clamp_height = 2.0;
    assert!(said(&d));
    d.layers[l as usize].clamp_height = 0.5;
    assert!(!said(&d));
}

#[test]
fn a_clearing_bit_too_fast_for_the_spindle_is_said() {
    let mut d = doc();
    d.material.machine = Some(MachineLimits { name: "M".into(), rpm_max: 12000.0, ..Default::default() });
    let issues = |d: &Document| pipeline::machine_issues(d, &d.tools);
    assert!(!issues(&d).iter().any(|i| i.contains("RPM")));
    d.ops[0].clear_tool = 1;
    assert!(issues(&d).iter().any(|i| i.contains("Clearing") && i.contains("24000")), "{:?}", issues(&d));
}

/// A project from somebody else that says its height map is 100,000 × 100,000 asked for gigabytes.
#[test]
fn a_height_maps_size_in_a_file_is_not_believed() {
    let mut v: serde_json::Value = serde_json::from_str(&project::save_project(&doc())).unwrap();
    v["reliefs"] = serde_json::json!([{"id": 1, "name": "x", "heights": {"nx": 100000, "ny": 100000, "data": "eJwDAAAAAAE="}}]);
    let d = project::load_project(&v.to_string()).unwrap();
    assert!(d.reliefs.iter().all(|r| r.height.len() < 1000));
}

#[test]
fn a_gcode_file_without_a_unit_word_is_asked_about() {
    let m = Default::default();
    let read = |t: &str| gimport::read_program(t, "x", &m);
    let body = "G90\nM3 S10000\nG0 X0 Y0 Z5\nG1 Z-1 F300\nG1 X25.4 F1000\nG0 Z5\nM5\n";
    assert!(read(body).no_unit);
    let mm = read(&format!("G21\n{body}"));
    assert!(!mm.no_unit && (mm.sections[0].feed_xy - 1000.0 / 25.4).abs() < 0.1);
}

#[test]
fn a_project_name_is_a_file_name() {
    assert_eq!(pipeline::clean_file_name("A/C Repair?_setup.html", ""), "A_C Repair__setup.html");
}
