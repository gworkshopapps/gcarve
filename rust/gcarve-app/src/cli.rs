// "This is the way, walk ye in it, when ye turn to the right hand, and when ye turn to the left." Isaiah 30:21 (KJV)
//! `gcarve <verb> …`: GCarve without its window (app standard §12), for scripts and batch jobs. The same engine as
//! the app and the AI-assistant tools (`mcp.rs`): files open through `files::load`, toolpaths come from
//! `pipeline::regenerate`, the check is `mcp::check`, the G-code `pipeline::export_tiled_with` with the safety list.
//! Writes only the files it is asked for; never sends anything to a machine.

use gcarve_core::document::Document;
use gcarve_core::pipeline;
use gcarve_ui::cli::{self, Args, Verb, FAILED, REFUSED, USAGE};
use serde_json::{json, Value};

const VERBS: &[Verb] = &[
    Verb { name: "info", args: "<file> [--json]", about: "What is in a drawing or project: board, sheets, layers, vectors, toolpaths, post." },
    Verb { name: "check", args: "<project.tlp> [--json]", about: "Work out every toolpath: cutting time, warnings, feeds advice, cutting-order and machine problems, safety findings." },
    Verb { name: "export", args: "<project.tlp> [--out <folder>] [--post <id>] [--air-cut] [--anyway] [--json]", about: "Write the G-code files (beside the project unless --out). Refuses (exit 3) when the safety check finds something, unless --anyway." },
    Verb { name: "convert", args: "<in> <out.svg|.dxf|.dwg|.tlp>", about: "Open any file GCarve reads (VCarve .crv, Carbide Create .c2d, PDF, DWG, LightBurn, …) and save the first sheet's vectors, or the whole project as .tlp." },
    Verb { name: "posts", args: "[--json]", about: "The G-code styles (posts) to name with export --post: the built-in ones and your own." },
    Verb { name: "fonts", args: "[--json]", about: "The fonts installed on this computer that the Text tool's Font list offers (besides GCarve's own)." },
    Verb { name: "mcp", args: "", about: "MCP server over stdio for AI assistants. Talks to the open GCarve window (Help › AI Assistants… must be switched on there)." },
];
const VALUED: &[&str] = &["out", "post"];

/// The command line, when the first argument is one of the verbs: runs it and returns the exit code. `None` = start
/// the window as usual.
pub fn run(args: impl IntoIterator<Item = String>) -> Option<i32> {
    let a = Args::parse(args, VERBS, VALUED)?;
    cli::attach_console();
    let version = env!("CARGO_PKG_VERSION");
    if a.verb == "help" || a.flag("help") {
        let one = (a.verb != "help").then_some(a.verb.as_str()).or(a.pos.first().map(|s| s.as_str()));
        print!("{}", cli::help("GCarve", version, VERBS, one));
        return Some(cli::OK);
    }
    if a.verb == "version" {
        return Some(cli::finish(a.json(), Ok((format!("GCarve {version}"), json!({"app": "GCarve", "version": version})))));
    }
    if a.verb == "mcp" {
        crate::mcp::stdio_bridge();
        return Some(cli::OK);
    }
    let known: &[&str] = match a.verb.as_str() {
        "export" => &["out", "post", "air-cut", "anyway"],
        _ => &[],
    };
    if let Some(f) = a.unknown(known) {
        return Some(cli::finish(a.json(), Err((USAGE, format!("gcarve {}: unknown option {f} (gcarve {} --help)", a.verb, a.verb)))));
    }
    let need = if a.verb == "convert" { 2 } else if matches!(a.verb.as_str(), "posts" | "fonts") { 0 } else { 1 };
    if a.pos.len() != need {
        return Some(cli::finish(a.json(), Err((USAGE, cli::help("GCarve", version, VERBS, Some(&a.verb))))));
    }
    let r = match a.verb.as_str() {
        "info" => open(&a.pos[0]).map(|(d, _, note)| info(&d, &note)),
        "check" => open(&a.pos[0]).map(|(d, _, _)| check(&d)),
        "export" => export(&a),
        "convert" => convert(&a.pos[0], &a.pos[1]),
        "posts" => Ok(posts()),
        "fonts" => Ok(fonts()),
        _ => unreachable!(),
    };
    Some(cli::finish(a.json(), r))
}

/// what `text::installed_fonts` offers in the Font list, worked out here and now
fn fonts() -> (String, Value) {
    let found = crate::text::scan_installed();
    let text = found.iter().map(|(f, p)| format!("{f}\t{}\n", p.display())).collect::<String>() + &format!("{} fonts", found.len());
    (text, json!(found.iter().map(|(f, p)| json!({"family": f, "file": p.display().to_string()})).collect::<Vec<_>>()))
}

type Answer = Result<(String, Value), (i32, String)>;

/// A file opened as File › Open does: (the document, project name, what the import said)
fn open(path: &str) -> Result<(Document, String, String), (i32, String)> {
    use crate::files::Loaded;
    let bytes = std::fs::read(path).map_err(|e| (FAILED, format!("{path}: {e}")))?;
    let p = std::path::Path::new(path);
    let file = p.file_name().and_then(|n| n.to_str()).unwrap_or(path);
    let stem = p.file_stem().and_then(|n| n.to_str()).unwrap_or("project").to_string();
    let mut doc = Document::default();
    match crate::files::load(&mut doc, file, &bytes) {
        Loaded::Project(d, note) => {
            let mut d = *d;
            crate::dialogs::relief::rehydrate(&mut d);
            Ok((d, stem, note))
        }
        Loaded::Imported(n, note) => Ok((doc, stem, format!("{n} vectors. {note}").trim().to_string())),
        Loaded::Error(e) => Err((FAILED, e)),
        Loaded::Gcode(_) => Err((FAILED, format!("{file} is G-code: open it in GCarve (File › Open) to choose its bits; the command line reads projects and drawings."))),
        Loaded::Image => Err((FAILED, format!("{file} is a picture: trace it in GCarve (File › Open) first."))),
        Loaded::Model => Err((FAILED, format!("{file} holds a 3D model: import it in GCarve and save the project."))),
        Loaded::Font(f) => Err((FAILED, format!("{file} is a font ({f}); it was added to GCarve's fonts."))),
    }
}

fn info(d: &Document, note: &str) -> (String, Value) {
    let m = &d.material;
    let sheets: Vec<Value> = (0..d.sheets.len().max(1))
        .map(|j| {
            let s = d.sheets.get(j).unwrap_or(m);
            json!({"name": d.sheet_name(j), "w": s.w, "h": s.h, "t": s.t, "vectors": d.shapes.iter().filter(|x| x.sheet as usize == j).count()})
        })
        .collect();
    let ops: Vec<Value> = d.ops.iter().map(|o| json!({"name": o.name, "bit": d.tools.get(o.tool.max(0) as usize).map(|t| t.name.as_str())})).collect();
    let v = json!({
        "board_in": {"w": m.w, "h": m.h, "t": m.t}, "post": m.post, "sheets": sheets,
        "layers": d.layers.iter().map(|l| l.name.as_str()).collect::<Vec<_>>(), "vectors": d.shapes.len(),
        "texts": d.texts.len(), "toolpaths": ops, "bits": d.tools.len(), "note": note,
    });
    let mut h = format!("Board {} × {} × {} in, post {}\n{} sheet(s), {} vectors on {} layer(s), {} toolpath(s)", m.w, m.h, m.t, m.post, sheets.len(), d.shapes.len(), d.layers.len(), d.ops.len());
    for o in &d.ops {
        h += &format!("\n  {}", o.name);
    }
    if !note.is_empty() {
        h += &format!("\n{note}");
    }
    (h, v)
}

fn check(d: &Document) -> (String, Value) {
    let v = crate::mcp::check(d);
    let list = |k: &str| v[k].as_array().map(|a| a.iter().filter_map(|x| x.as_str()).map(|s| format!("\n  {s}")).collect::<String>()).unwrap_or_default();
    let mut h = format!("{} toolpath(s), about {} min", d.ops.len(), v["minutes"]);
    for (title, k) in [("Warnings", "warnings"), ("Cutting order", "order_problems"), ("Machine", "machine_problems"), ("Safety", "safety")] {
        let l = list(k);
        if !l.is_empty() {
            h += &format!("\n{title}:{l}");
        }
    }
    (h, v)
}

fn export(a: &Args) -> Answer {
    let path = &a.pos[0];
    let (doc, name, _) = open(path)?;
    if doc.ops.is_empty() {
        return Err((FAILED, format!("{path} has no toolpaths: add them in GCarve first.")));
    }
    let user = crate::posts::UserPosts::load();
    let post = match a.value("post") {
        Some(id) => user.all().into_iter().map(|(p, _)| p).find(|p| p.id == id).ok_or((USAGE, format!("no post \"{id}\" (gcarve posts lists them)")))?,
        None => pipeline::active_post(&doc, &|id| user.find(id)),
    };
    if let Some((id, _)) = pipeline::post_missing(&doc, &post).filter(|_| a.value("post").is_none()) {
        return Err((FAILED, format!("The drawing's G-code style \"{id}\" is not on this computer: add it in GCarve, or name another with --post (gcarve posts lists them).")));
    }
    let raise = if a.flag("air-cut") { pipeline::air_cut_raise(&doc) } else { 0.0 };
    let gen = pipeline::regenerate(&doc);
    let ts = chrono::Local::now().format("%I:%M %p, %A %B %-d %Y").to_string();
    let r = pipeline::export_tiled_with(&doc, &gen, &name, &ts, raise, &post, None, false);
    if r.files.is_empty() && !r.left_out.is_empty() {
        return Err((FAILED, format!("Nothing written: every toolpath of {path} is switched off in GCarve's list.")));
    }
    if !r.safety.is_empty() && !a.flag("anyway") {
        let v = json!({"written": [], "safety": r.safety, "refused": true});
        if a.json() {
            println!("{}", serde_json::to_string_pretty(&v).unwrap_or_default());
        }
        return Err((REFUSED, format!("Nothing written: the safety check found\n  {}\nFix them in GCarve, or add --anyway to write the files regardless.", r.safety.join("\n  "))));
    }
    let dir = a.value("out").map(std::path::PathBuf::from).unwrap_or_else(|| std::path::Path::new(path).parent().map(|p| p.to_path_buf()).unwrap_or_default());
    std::fs::create_dir_all(&dir).map_err(|e| (FAILED, format!("{}: {e}", dir.display())))?;
    let mut written = Vec::new();
    for f in &r.files {
        let p = dir.join(&f.filename);
        gcarve_ui::store::write_file(&p, f.text.as_bytes()).map_err(|e| (FAILED, format!("{}: {e}", p.display())))?;
        written.push(p.display().to_string());
    }
    let out = if r.left_out.is_empty() { String::new() } else { format!("\nSwitched off in GCarve, not in the files: {}", r.left_out.join(", ")) };
    let h = format!("{} file(s) with the {} post:\n  {}{out}{}", written.len(), post.name, written.join("\n  "), if r.safety.is_empty() { String::new() } else { format!("\nSafety (written anyway):\n  {}", r.safety.join("\n  ")) });
    Ok((h, json!({"written": written, "post": post.id, "safety": r.safety, "left_out": r.left_out, "minutes": gen.minutes.iter().zip(&doc.ops).filter(|(_, o)| o.visible).map(|(m, _)| m).sum::<f64>()})))
}

fn convert(from: &str, to: &str) -> Answer {
    let (doc, _, note) = open(from)?;
    let ext = to.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    let items: Vec<(&gcarve_core::geom::Contour, &str)> = doc.shapes.iter().filter(|s| doc.shape_visible(s)).map(|s| (&s.c, doc.layers.get(s.layer as usize).map_or("", |l| l.name.as_str()))).collect();
    let bytes = match ext.as_str() {
        "tlp" => crate::files::project_file(&doc),
        "svg" => gcarve_core::svg::export_svg(&items, doc.material.w, doc.material.h).into_bytes(),
        "dxf" => gcarve_core::dxf::export_dxf(&items).into_bytes(),
        "dwg" => crate::files::dxf_to_dwg(&gcarve_core::dxf::export_dxf(&items)).map_err(|e| (FAILED, e))?,
        _ => return Err((USAGE, format!("{to}: convert writes .svg, .dxf, .dwg or .tlp"))),
    };
    gcarve_ui::store::write_file(std::path::Path::new(to), bytes.as_ref()).map_err(|e| (FAILED, format!("{to}: {e}")))?;
    let n = if ext == "tlp" { doc.shapes.len() } else { items.len() };
    Ok((format!("{to}: {n} vectors{}", if note.is_empty() { String::new() } else { format!(" ({note})") }), json!({"written": to, "vectors": n, "note": note})))
}

fn posts() -> (String, Value) {
    let all = crate::posts::UserPosts::load().all();
    let h = all.iter().map(|(p, own)| format!("{:<28} {}{}", p.id, p.name, if *own { "  (yours)" } else { "" })).collect::<Vec<_>>().join("\n");
    (h, Value::Array(all.iter().map(|(p, own)| json!({"id": p.id, "name": p.name, "yours": own})).collect()))
}

#[cfg(test)]
mod tests {
    fn args(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    /// the showcase through every verb: info / check answer, export writes files (or refuses with exit 3), convert
    /// writes SVG and a project that opens again; a plain file name still starts the window
    #[test]
    fn the_command_line_reads_checks_exports_and_converts() {
        let dir = std::env::temp_dir().join(format!("gcarve-cli-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let tlp = concat!(env!("CARGO_MANIFEST_DIR"), "/../../samples/showcase.tlp");
        assert_eq!(super::run(args(&["info", tlp, "--json"])), Some(0));
        assert_eq!(super::run(args(&["check", tlp])), Some(0));
        assert_eq!(super::run(args(&["fonts", "--json"])), Some(0));
        let out = dir.join("g");
        let code = super::run(args(&["export", tlp, "--out", out.to_str().unwrap()])).unwrap();
        assert!(code == 0 || code == 3, "{code}");
        assert_eq!(super::run(args(&["export", tlp, "--out", out.to_str().unwrap(), "--anyway"])), Some(0));
        assert!(std::fs::read_dir(&out).unwrap().count() > 0);
        let svg = dir.join("v.svg");
        assert_eq!(super::run(args(&["convert", tlp, svg.to_str().unwrap()])), Some(0));
        assert!(std::fs::read_to_string(&svg).unwrap().contains("<svg"));
        let again = dir.join("p.tlp");
        assert_eq!(super::run(args(&["convert", svg.to_str().unwrap(), again.to_str().unwrap()])), Some(0));
        assert_eq!(super::run(args(&["info", again.to_str().unwrap()])), Some(0));
        assert_eq!(super::run(args(&["export", tlp, "--bogus"])), Some(2));
        assert_eq!(super::run(args(&["check", "/nonexistent.tlp"])), Some(1));
        assert_eq!(super::run(args(&["drawing.svg"])), None);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
