//! The app's own feed suggestions for every bit of the database, as JSON lines: the website's calculator
//! (site/public/assets/feeds.js) must give the same numbers. `cargo run --release --example feeds_vectors <data folder>`
use gcarve_core::{catalog::Catalog, document::Document, pipeline};

fn main() {
    let dir = std::path::PathBuf::from(std::env::args().nth(1).expect("data folder"));
    let read = |sub: &str| -> Vec<(String, String)> {
        let mut v: Vec<_> = std::fs::read_dir(dir.join(sub)).unwrap().map(|e| e.unwrap().path()).filter(|p| p.extension().is_some_and(|x| x == "json") && p.file_name().unwrap() != "chipload.json").collect();
        v.sort();
        v.into_iter().map(|p| (p.file_name().unwrap().to_string_lossy().into_owned(), std::fs::read_to_string(p).unwrap())).collect()
    };
    let (m, b) = (read("machines"), read("bits"));
    fn refs(v: &[(String, String)]) -> Vec<(&str, &str)> {
        v.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect()
    }
    let (cat, _) = Catalog::load(&refs(&m), &refs(&b), &std::fs::read_to_string(dir.join("bits/chipload.json")).unwrap());
    let mats = ["Softwood", "Hardwood", "Plywood", "MDF", "Acrylic", "Aluminum", "Foam"];
    let mut doc = Document::default();
    for (i, bit) in cat.bits.iter().enumerate() {
        let (t, mi) = (cat.bit_tool(bit), &cat.machines[i * 7 % cat.machines.len()]);
        doc.material.machine = Some(mi.limits(mi.default_spindle()));
        doc.material.kind = mats[i % 7].into();
        let s = pipeline::suggest(&doc, &t);
        let feed = s.feed_xy * [0.3, 0.8, 1.0, 1.3, 2.5][i % 5];
        let a = pipeline::assess(&doc, &t, feed, s.feed_z, s.rpm, s.stepdown);
        println!("{}", serde_json::json!([bit.maker, bit.part_number, mi.title(), i % 7, s.rpm, s.feed_xy, s.feed_z, s.stepdown, feed, a.meter, a.message.split(':').next()]));
    }
}
