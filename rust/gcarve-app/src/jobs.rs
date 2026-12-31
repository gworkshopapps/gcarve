//! Job folders (Qt app/jobs.*): a job is a folder under the jobs root holding `.tlp` projects, `job.json`
//! (status/notes), `gcode/` with the current G-code and `gcode/history/` with earlier revisions
//! (`<file>.r<N>.<stamp>.<ext>`). Exported file names are prefixed with the project stem. Desktop only (file system).
#![cfg(not(target_arch = "wasm32"))]

#[allow(unused_imports)] // a file may only use it under one cfg
use gcarve_ui::i18n;
use gcarve_core::{pipeline, project};
use std::path::{Path, PathBuf};

const GCODE_EXTS: [&str; 9] = ["nc", "tap", "gcode", "ngc", "txt", "cnc", "gc", "mmg", "sbp"];
pub const STATUSES: [&str; 4] = ["Planned", "In progress", "Cut", "Delivered"]; // i18n

#[derive(Clone, Debug, Default)]
pub struct ProjectInfo {
    pub name: String,
    pub path: PathBuf,
    pub modified: String,
    pub exported: String,
    pub files: usize,
    pub revision: i32,
    pub stale: bool,
}

#[derive(Clone, Debug, Default)]
pub struct JobInfo {
    pub name: String,
    pub path: PathBuf,
    pub status: String,
    pub notes: String,
    pub projects: Vec<ProjectInfo>,
}

#[derive(Clone, Debug)]
pub struct Revision {
    pub name: String,
    pub path: PathBuf,
    pub rev: i32,
    pub time: String,
}

pub struct Jobs {
    pub root: PathBuf,
    pub jobs: Vec<JobInfo>,
    pub status: String,
}

fn fmt_time(t: std::time::SystemTime) -> String {
    chrono::DateTime::<chrono::Local>::from(t).format("%-d %b %Y, %-I:%M %p").to_string()
}

/// job.json's words, however an editor saved it (ANSI: a "ü" comes out as "\u{fffd}", and the rest is kept)
fn meta_text(job: &Path) -> std::io::Result<String> {
    let b = std::fs::read(job.join("job.json"))?;
    Ok(String::from_utf8_lossy(&b).trim_start_matches('\u{feff}').trim().to_string())
}
fn read_meta(job: &Path) -> serde_json::Value {
    meta_text(job).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or(serde_json::json!({}))
}
/// Whole or not at all; one that is there and can't be read (a slip made by hand) is not written over.
fn write_meta(job: &Path, v: &serde_json::Value) -> Result<(), String> {
    let p = job.join("job.json");
    let said = |e: &dyn std::fmt::Display| i18n::tf("Cannot write {p}: {e}", &[("p", &p.display()), ("e", e)]);
    match meta_text(job) {
        // (an empty one is what a full disk left behind)
        Ok(t) if t.is_empty() => {}
        Ok(t) => _ = serde_json::from_str::<serde_json::Value>(&t).map_err(|e| said(&e))?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(said(&e)),
    }
    gcarve_ui::store::write_file(&p, serde_json::to_string_pretty(v).unwrap_or_default().as_bytes()).map_err(|e| said(&e))
}

/// revision number in "<stem>.r<N>.<stamp>.<ext>"
pub fn revision_of(name: &str) -> i32 {
    // (the last one: "sign.rev2_01.r3.20261230-1000.nc")
    name.rmatch_indices(".r").find_map(|(i, _)| name[i + 2..].split_once('.')?.0.parse().ok()).unwrap_or(0)
}

/// the post header carries the export time: ignore it when deciding whether the G-code actually changed
/// ponytail: drops whole lines holding a "hh:mm AM/PM, weekday month day year" stamp instead of a regex
fn without_timestamps(text: &str) -> String {
    text.lines().filter(|l| !((l.contains(" AM, ") || l.contains(" PM, ")) && l.split_whitespace().any(|y| y.len() == 4 && y.chars().all(|c| c.is_ascii_digit())))).collect::<Vec<_>>().join("\n")
}

/// Archive the file at `path` (if present and different from `text`) into `history/` next to it; returns the
/// revision number the new file will have.
/// An error when it can't be kept: then the caller must not write over it.
pub fn archive_revision(path: &Path, text: &str) -> Result<i32, String> {
    let dir = path.parent().unwrap_or(Path::new("."));
    let hist = dir.join("history");
    let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let ext = path.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    let prev = std::fs::read_dir(&hist).map(|rd| rd.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n.starts_with(&format!("{stem}.r"))).map(|n| revision_of(&n)).max().unwrap_or(0)).unwrap_or(0);
    let said = |e: std::io::Error| i18n::tf("Cannot write {p}: {e}", &[("p", &path.display()), ("e", &e)]);
    let old = match std::fs::read(path) {
        Ok(b) => String::from_utf8_lossy(&b).into_owned(), // (an editor at the machine may have saved it as ANSI)
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(prev + 1),
        Err(e) => return Err(said(e)),
    };
    if without_timestamps(&old) == without_timestamps(text) {
        return Ok(prev + 1); // identical: nothing to archive, same revision
    }
    std::fs::create_dir_all(&hist).map_err(said)?;
    let stamp = std::fs::metadata(path).and_then(|m| m.modified()).map(|t| chrono::DateTime::<chrono::Local>::from(t).format("%Y%m%d-%H%M").to_string()).unwrap_or_default();
    std::fs::rename(path, hist.join(format!("{stem}.r{}.{stamp}{ext}", prev + 1))).map_err(said)?;
    Ok(prev + 2)
}

/// Is `file` G-code of the project `stem`? Not when another project of the job has the longer name that fits:
/// "sign_back_01.nc" is sign_back's, not sign's.
fn belongs(file: &str, stem: &str, stems: &[String]) -> bool {
    let of = |s: &str| file.strip_prefix(s).is_some_and(|r| r.starts_with('_'));
    of(stem) && !stems.iter().any(|s| s.len() > stem.len() && of(s))
}
fn stems_in(job: &Path) -> Vec<String> {
    let all = std::fs::read_dir(job).map(|rd| rd.flatten().map(|e| e.path()).collect::<Vec<_>>()).unwrap_or_default();
    all.iter().filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("tlp"))).filter_map(|p| Some(p.file_stem()?.to_string_lossy().into_owned())).collect()
}

/// a typed job or project name as a file name: no folders in it
fn clean_name(name: &str) -> String {
    name.trim().chars().map(|c| if matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') { '-' } else { c }).collect()
}

impl Jobs {
    /// Screenshot sample (Qt `--dialog jobs`): a fresh root in the temp dir with one job holding the showcase
    /// project, exported once. Never persisted as the user's root.
    pub fn sample() -> Self {
        let root = std::env::temp_dir().join("gcarve-shot-jobs");
        let _ = std::fs::remove_dir_all(&root);
        let mut j = Jobs { root, jobs: Vec::new(), status: String::new() };
        if let Some(job) = j.create(i18n::t("Smith sign")) {
            let src = std::env::args().skip(1).find(|a| a.ends_with(".tlp")).map(PathBuf::from);
            if let Some(p) = src.and_then(|s| j.add_project(&job, &s)) {
                j.export_project(&p, &crate::posts::UserPosts::default());
            }
        }
        j
    }

    pub fn load() -> Self {
        let root = crate::store::load("jobs-root.txt").map(|s| PathBuf::from(s.trim())).filter(|p| !p.as_os_str().is_empty()).unwrap_or_else(|| std::env::var("HOME").or_else(|_| std::env::var("USERPROFILE")).map(|h| PathBuf::from(h).join(i18n::t("Documents/GCarve Jobs"))).unwrap_or_else(|_| PathBuf::from(i18n::t("GCarve Jobs"))));
        let mut j = Jobs { root, jobs: Vec::new(), status: String::new() };
        j.refresh();
        j
    }
    pub fn set_root(&mut self, dir: PathBuf) {
        self.root = dir;
        crate::store::save("jobs-root.txt", &self.root.to_string_lossy());
        self.refresh();
    }

    /// the job folder a project sits in (direct child of the root), if any
    pub fn job_for(&self, project: &Path) -> Option<PathBuf> {
        let rel = project.strip_prefix(&self.root).ok()?;
        let first = rel.components().next()?;
        (rel.components().count() >= 2).then(|| self.root.join(first))
    }

    fn gcode_for(job: &Path, stem: &str) -> Vec<PathBuf> {
        let stems = stems_in(job);
        let mut v: Vec<PathBuf> = std::fs::read_dir(job.join("gcode")).map(|rd| rd.flatten().map(|e| e.path()).filter(|p| p.is_file() && p.extension().is_some_and(|e| GCODE_EXTS.contains(&e.to_string_lossy().to_ascii_lowercase().as_str())) && p.file_stem().is_some_and(|s| belongs(&s.to_string_lossy(), stem, &stems))).collect()).unwrap_or_default();
        v.sort();
        v
    }

    pub fn revisions(&self, project: &Path) -> Vec<Revision> {
        let Some(job) = self.job_for(project) else { return Vec::new() };
        let stem = project.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let stems = stems_in(&job);
        let mut out: Vec<(std::time::SystemTime, Revision)> = std::fs::read_dir(job.join("gcode/history")).map(|rd| rd.flatten().filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            if !belongs(&name, &stem, &stems) {
                return None;
            }
            let t = e.metadata().and_then(|m| m.modified()).unwrap_or(std::time::UNIX_EPOCH);
            Some((t, Revision { rev: revision_of(&name), time: fmt_time(t), path: e.path(), name }))
        }).collect()).unwrap_or_default();
        out.sort_by_key(|a| std::cmp::Reverse(a.0));
        out.into_iter().map(|(_, r)| r).collect()
    }

    pub fn refresh(&mut self) {
        self.jobs.clear();
        let mut dirs: Vec<PathBuf> = std::fs::read_dir(&self.root).map(|rd| rd.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect()).unwrap_or_default();
        dirs.sort();
        for job in dirs {
            let meta = read_meta(&job);
            let mut projects = Vec::new();
            let mut files: Vec<PathBuf> = std::fs::read_dir(&job).map(|rd| rd.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("tlp"))).collect()).unwrap_or_default();
            files.sort();
            for pf in files {
                let stem = pf.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
                let gc = Self::gcode_for(&job, &stem);
                let exported = gc.iter().filter_map(|g| std::fs::metadata(g).and_then(|m| m.modified()).ok()).max();
                let modified = std::fs::metadata(&pf).and_then(|m| m.modified()).ok();
                let rev = self.revisions(&pf).iter().map(|r| r.rev).max().unwrap_or(0);
                projects.push(ProjectInfo {
                    name: stem,
                    path: pf,
                    modified: modified.map(fmt_time).unwrap_or_default(),
                    exported: exported.map(fmt_time).unwrap_or_default(),
                    files: gc.len(),
                    revision: if gc.is_empty() { 0 } else { rev + 1 },
                    stale: matches!((exported, modified), (Some(e), Some(m)) if m > e + std::time::Duration::from_secs(2)),
                });
            }
            self.jobs.push(JobInfo { name: job.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(), path: job, status: meta.get("status").and_then(|v| v.as_str()).unwrap_or(i18n::t("Planned")).to_string(), notes: meta.get("notes").and_then(|v| v.as_str()).unwrap_or("").to_string(), projects });
        }
    }

    /// An empty project in a job folder; one of that name stays as it is (it was replaced by the empty one, unasked).
    pub fn new_project(&mut self, job: &Path, name: &str) -> Option<PathBuf> {
        let name = clean_name(name);
        let path = job.join(format!("{name}.tlp"));
        if !job.is_dir() || path.exists() {
            self.status = if path.exists() { i18n::tf("{name} is already in this job", &[("name", &name)]) } else { i18n::t("Choose a job first").into() };
            return None;
        }
        let mut doc = gcarve_core::document::Document::default();
        doc.tools = crate::toollib::load();
        if let Err(e) = gcarve_ui::store::write_file(&path, &crate::files::project_file(&doc)) {
            self.status = i18n::tf("Cannot save {path}: {e}", &[("path", &(path.display())), ("e", &e)]);
            return None;
        }
        self.refresh();
        Some(path)
    }

    pub fn create(&mut self, name: &str) -> Option<PathBuf> {
        let clean = clean_name(name);
        if clean.is_empty() {
            self.status = i18n::t("Give the job a name").into();
            return None;
        }
        let job = self.root.join(&clean);
        if job.exists() {
            self.status = i18n::tf("A job called \"{clean}\" already exists", &[("clean", &clean)]);
            return None;
        }
        if std::fs::create_dir_all(job.join("gcode")).is_err() {
            self.status = i18n::tf("Cannot create {job}", &[("job", &(job.display()))]);
            return None;
        }
        let meta = write_meta(&job, &serde_json::json!({"status": "Planned", "created": chrono::Local::now().to_rfc3339()}));
        self.status = meta.err().unwrap_or_else(|| i18n::tf("Created job {clean}", &[("clean", &clean)]));
        self.refresh();
        Some(job)
    }

    pub fn set_meta(&mut self, job: &Path, key: &str, value: &str) -> Result<(), String> {
        let mut m = read_meta(job);
        if m.get(key).and_then(|v| v.as_str()) == Some(value) {
            return Ok(());
        }
        m[key] = serde_json::Value::String(value.to_string());
        write_meta(job, &m)?;
        self.refresh();
        Ok(())
    }

    pub fn add_project(&mut self, job: &Path, src: &Path) -> Option<PathBuf> {
        let dst = job.join(src.file_name()?);
        if dst.exists() {
            self.status = format!("{} is already in this job", dst.file_name().unwrap_or_default().to_string_lossy());
            return None;
        }
        if std::fs::copy(src, &dst).is_err() {
            self.status = i18n::tf("Cannot copy {src}", &[("src", &(src.display()))]);
            return None;
        }
        self.status = crate::i18n::tf("Added {name}", &[("name", &dst.file_name().unwrap_or_default().to_string_lossy())]);
        self.refresh();
        Some(dst)
    }

    /// Export the *saved* project file's G-code into `<job>/gcode`, archiving earlier revisions.
    pub fn export_project(&mut self, project: &Path, user_posts: &crate::posts::UserPosts) -> String {
        let Some(job) = self.job_for(project) else { return i18n::t("Not inside a job folder").into() };
        let r = (|| -> Result<String, String> {
            let text = crate::files::project_text(&std::fs::read(project).map_err(|e| e.to_string())?)?;
            let mut doc = project::load_project(&text)?;
            crate::catalog::fill_limits(&mut doc.tools);
            let stem = project.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
            export_to_dir(&doc, &stem, &job.join("gcode"), user_posts)
        })();
        self.status = r.unwrap_or_else(|e| e);
        self.refresh();
        self.status.clone()
    }

    pub fn export_job(&mut self, job: &Path, user_posts: &crate::posts::UserPosts) -> String {
        let projects: Vec<PathBuf> = self.jobs.iter().find(|j| j.path == job).map(|j| j.projects.iter().map(|p| p.path.clone()).collect()).unwrap_or_default();
        if projects.is_empty() {
            self.status = i18n::t("No projects in this job yet").into();
            return self.status.clone();
        }
        let notes: Vec<String> = projects.iter().map(|p| format!("{}: {}", p.file_stem().unwrap_or_default().to_string_lossy(), self.export_project(p, user_posts))).collect();
        self.status = notes.join("\n");
        self.status.clone()
    }

    pub fn reveal(path: &Path) {
        crate::files::open_with_os(if path.is_dir() { path } else { path.parent().unwrap_or(path) });
    }
}

/// After an export of `written`: another order or bit gives other names, so what is left of the export before would lie
/// among the new files. After a whole export (`all`) it goes to history/, else it is only named. What to tell the person.
/// Only names an export makes ("sign_01_…", "sign_Sheet2_01_…"): what somebody put there by hand stays.
pub fn older_files(dir: &Path, stem: &str, written: &[String], all: bool) -> Result<String, String> {
    let numbered = |n: &str| {
        let rest = n.strip_prefix(stem).and_then(|r| r.strip_prefix('_')).unwrap_or_default();
        let rest = rest.strip_prefix("Sheet").and_then(|r| r.split_once('_')).filter(|(k, _)| k.parse::<u32>().is_ok()).map_or(rest, |(_, r)| r);
        let b = rest.as_bytes();
        b.len() > 2 && b[0].is_ascii_digit() && b[1].is_ascii_digit() && b[2] == b'_'
    };
    let (mut old, name) = (Vec::new(), |p: &Path| p.file_name().unwrap_or_default().to_string_lossy().into_owned());
    // (Mac and Windows: a name that differs in capitals only is the same file)
    for p in Jobs::gcode_for(dir.parent().unwrap_or(dir), stem).into_iter().filter(|p| p.parent() == Some(dir) && numbered(&name(p)) && !written.iter().any(|w| w.to_lowercase() == name(p).to_lowercase())) {
        if all {
            archive_revision(&p, "")?;
        }
        old.push(name(&p));
    }
    let names = old.join(", ");
    Ok(match (old.is_empty(), all) {
        (true, _) => String::new(),
        (_, true) => format!(". {}", i18n::tf("Older files moved to history: {names}", &[("names", &names)])),
        (_, false) => format!(". {}", i18n::tf("Other G-code of this project in the folder: {names}", &[("names", &names)])),
    })
}

/// Regenerate + post the document into `dir` (files prefixed with `stem`), every existing file archived first.
/// Shared by the Jobs dialog and the app's export when the open project lives inside a job.
pub fn export_to_dir(doc: &gcarve_core::document::Document, stem: &str, dir: &Path, user_posts: &crate::posts::UserPosts) -> Result<String, String> {
    let gen = pipeline::regenerate(doc);
    let ts = chrono::Local::now().format("%I:%M %p, %A %B %-d %Y").to_string();
    let post = pipeline::active_post(doc, &|id| user_posts.find(id));
    if let Some((name, post)) = pipeline::post_missing(doc, &post) {
        // another style would stand in for it
        return Err(i18n::tf("This drawing's G-code style “{name}” is not on this computer. The files would be written as {post}: choose the style for your machine first.", &[("name", &name), ("post", &post)]));
    }
    let r = pipeline::export(doc, &gen, stem, &ts, 0.0, &post);
    if r.files.is_empty() {
        return Err(if r.left_out.is_empty() { i18n::t("nothing to export") } else { i18n::t("Every toolpath is switched off in the list: click its eye to switch one on.") }.into());
    }
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let mut names = Vec::new();
    for f in &r.files {
        let p = dir.join(&f.filename);
        let rev = archive_revision(&p, &f.text)?;
        gcarve_ui::store::write_file(&p, f.text.as_bytes()).map_err(|e| i18n::tf("Cannot write {p}: {e}", &[("p", &(p.display())), ("e", &e)]))?;
        names.push(format!("{} (r{rev})", f.filename));
    }
    let mut msg = crate::i18n::tf("Exported {names}", &[("names", &names.join(", "))]);
    msg += &older_files(dir, stem, &r.files.iter().map(|f| f.filename.clone()).collect::<Vec<_>>(), r.left_out.is_empty())?;
    if !r.left_out.is_empty() {
        msg += &format!(". {}", i18n::tf("Not in the files ({n}): {names}", &[("n", &r.left_out.len()), ("names", &r.left_out.join(", "))]));
    }
    if !r.safety.is_empty() {
        msg += &format!(" ⚠ {}", r.safety.iter().map(|w| i18n::msg(w)).collect::<Vec<_>>().join("; "));
    }
    Ok(msg)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn revisions_archive_only_real_changes() {
        let dir = std::env::temp_dir().join(format!("gcarve-jobs-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("sign_01_endmill.tap");
        assert_eq!(archive_revision(&f, "G0 Z1\n"), Ok(1)); // nothing there yet
        std::fs::write(&f, "[ 09:09 PM, Tuesday December 17 2024 ]\nG0 Z1\n").unwrap();
        assert_eq!(archive_revision(&f, "[ 10:00 AM, Monday January 6 2025 ]\nG0 Z1\n"), Ok(1)); // only the stamp differs
        assert!(f.exists());
        assert_eq!(archive_revision(&f, "G0 Z2\n"), Ok(2));
        assert!(!f.exists());
        let hist: Vec<String> = std::fs::read_dir(dir.join("history")).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        assert_eq!(hist.len(), 1);
        assert!(hist[0].starts_with("sign_01_endmill.r1.") && hist[0].ends_with(".tap"), "{hist:?}");
        assert_eq!(revision_of(&hist[0]), 1);
        std::fs::write(&f, "G0 Z2\n").unwrap();
        assert_eq!(archive_revision(&f, "G0 Z3\n"), Ok(3));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Review of 2026-12-30
    #[test]
    fn job_files_keep_what_was_written_by_hand_and_tell_old_from_new() {
        use gcarve_core::document::{Document, Op, Shape, Tool};
        let root = std::env::temp_dir().join(format!("gcarve-jobs-own-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let mut j = Jobs { root: root.clone(), jobs: Vec::new(), status: String::new() };
        let job = j.create("Sign").unwrap();
        let g = job.join("gcode");
        let list = |d: &Path| { let mut v: Vec<String> = std::fs::read_dir(d).map(|r| r.flatten().filter(|e| e.path().is_file()).map(|e| e.file_name().to_string_lossy().into_owned()).collect()).unwrap_or_default(); v.sort(); v };
        // saved as ANSI at the machine
        let f = g.join("x_01.nc");
        std::fs::write(&f, b"(K\xfchlung)\nG0 Z1\n").unwrap();
        assert_eq!(archive_revision(&f, "G0 Z2\n"), Ok(2));
        assert_eq!(list(&g.join("history")).len(), 1);
        assert_eq!((revision_of("sign.rev2_01_x.r3.20261230-1000.nc"), revision_of("sign.rev2_01_x.nc")), (3, 0));
        // a slip in job.json
        std::fs::write(job.join("job.json"), r#"{"notes":"Oak",}"#).unwrap();
        assert!(j.set_meta(&job, "status", "Cut").is_err() && std::fs::read_to_string(job.join("job.json")).unwrap().contains("Oak"));
        std::fs::write(job.join("job.json"), b"{\"notes\":\"f\xfcr Oak\"}").unwrap();
        j.set_meta(&job, "status", "Cut").unwrap();
        assert!(std::fs::read_to_string(job.join("job.json")).unwrap().contains("Oak"));
        std::fs::write(job.join("job.json"), "").unwrap();
        assert!(j.set_meta(&job, "status", "Cut").is_ok(), "an empty one is written anew");
        // sign_back's file is not sign's
        for n in ["sign.tlp", "sign_back.tlp"] {
            std::fs::write(job.join(n), "").unwrap();
        }
        std::fs::write(g.join("sign_back_01_x.nc"), "G0").unwrap();
        for own in ["sign_fixture.nc", "sign_v2_01_x.nc"] {
            std::fs::write(g.join(own), "G0").unwrap();
        }
        assert!(Jobs::gcode_for(&job, "sign").len() == 2 && Jobs::gcode_for(&job, "sign_back").len() == 1);
        // the toolpaths change places: other names, and none of the old ones among them
        let mut d = Document::default();
        d.tools = [("V", 0.25), ("Mill", 0.125)].map(|(n, dia)| Tool { name: n.into(), diameter: dia, stepdown: 0.1, feed_xy: 50.0, feed_z: 20.0, rpm: 9000, ..Default::default() }).to_vec();
        d.shapes = vec![Shape { id: 1, c: gcarve_core::geom::make_rect(2.0, 2.0, 5.0, 5.0), ..Default::default() }];
        d.ops = [0, 1].map(|t| Op { name: format!("P{t}"), tool: t, depth: 0.1, shape_ids: vec![1], ..Default::default() }).to_vec();
        d.material.post = "grbl-in".into();
        d.sync_sheet();
        let posts = crate::posts::UserPosts::default();
        export_to_dir(&d, "sign", &g, &posts).unwrap();
        d.ops.swap(0, 1);
        export_to_dir(&d, "sign", &g, &posts).unwrap();
        let now = Jobs::gcode_for(&job, "sign");
        assert_eq!(now.len(), 4, "two new ones, and the two that are nobody's export: {now:?}");
        assert!(g.join("sign_back_01_x.nc").exists());
        // its style isn't here
        d.material.post = "user-gone".into();
        d.sync_sheet();
        assert!(export_to_dir(&d, "sign", &g, &posts).is_err_and(|e| e.contains("user-gone")));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn job_for_and_create() {
        let root = std::env::temp_dir().join(format!("gcarve-jobs-root-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let mut j = Jobs { root: root.clone(), jobs: Vec::new(), status: String::new() };
        let job = j.create("Smith / sign").unwrap();
        assert!(job.ends_with("Smith - sign") && job.join("gcode").is_dir());
        assert!(j.create("Smith / sign").is_none());
        assert_eq!(j.job_for(&job.join("a.tlp")), Some(job.clone()));
        assert_eq!(j.job_for(&root.join("a.tlp")), None);
        j.set_meta(&job, "status", "Cut").unwrap();
        assert_eq!(j.jobs[0].status, "Cut");
        let _ = std::fs::remove_dir_all(&root);
    }
}
