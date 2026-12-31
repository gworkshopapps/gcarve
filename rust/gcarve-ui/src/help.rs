// "Behold, I will do a new thing; now it shall spring forth; shall ye not know it?" Isaiah 43:19 (KJV)
//! Help ▸ Report a Bug / Request a Change / Check for Updates, shared by GCarve and GSketch. The app calls `init` once
//! (its GitHub repo for releases, its version); a newer release is announced (status + menu) and "Install update" downloads
//! this computer's file and opens it, falling back to the download page in the browser when that fails.

use crate::i18n;
use crate::cloud::Cloud;
use crate::{theme, widgets};
use eframe::egui::{self, RichText};
use std::sync::{Mutex, OnceLock};

static INFO: OnceLock<(&'static str, &'static str)> = OnceLock::new();
/// (tag without "v", release page) of the newest release; None until the answer lands
static NEWEST: Mutex<Option<(String, String)>> = Mutex::new(None);
static FAILED: Mutex<bool> = Mutex::new(false);
/// the version the newest release calls urgent (see `urgent_since`)
static URGENT: Mutex<Option<String>> = Mutex::new(None);
/// the newest release's file for this computer (see `asset_suffix`): its direct link, size and checksum
#[cfg(not(target_arch = "wasm32"))]
static ASSET: Mutex<Option<crate::download::Asset>> = Mutex::new(None);
/// what has arrived of a file (its link): a try that broke off or was cancelled goes on from here
#[cfg(not(target_arch = "wasm32"))]
static PART: Mutex<(String, Vec<u8>)> = Mutex::new((String::new(), Vec::new()));
/// counts the downloads: one that is no longer the newest has been cancelled
static TRY: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
/// where "Install update" sends people when the download or opening fails (`set_download_page`; default the release page)
static PAGE: OnceLock<&'static str> = OnceLock::new();
static UPDATE: Mutex<Upd> = Mutex::new(Upd::Idle);
/// The last problem the app showed (Cloud::report notes every one): (what went wrong, when it was first seen on screen,
/// egui seconds; None until the next frame). The status bar offers "Report this" for a while after.
static PROBLEM: Mutex<Option<(String, Option<f64>)>> = Mutex::new(None);

/// Apps that want the "it stopped last time" report form at start (crash.txt from their panic hook) call this once.
/// Off by default: GSketch offers its own.
pub fn offer_crash_reports() {
    CRASH_OFFER.store(true, std::sync::atomic::Ordering::Relaxed);
}
static CRASH_OFFER: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Something went wrong in front of the user: remember it so they can report it in one click.
pub fn note_problem(text: &str) {
    *PROBLEM.lock().unwrap_or_else(|e| e.into_inner()) = Some((text.chars().take(2000).collect(), None));
}

/// The problem to offer a report for: shown in the last 90 s and not reported or dismissed yet.
pub fn recent_problem(now: f64) -> Option<String> {
    let mut p = PROBLEM.lock().unwrap_or_else(|e| e.into_inner());
    let (text, at) = p.as_mut()?;
    let at = *at.get_or_insert(now);
    (now - at < 90.0).then(|| text.clone())
}

fn forget_problem() {
    *PROBLEM.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

#[derive(Clone, PartialEq)]
enum Upd {
    Idle,
    /// bytes so far, of all (0 = not known)
    Downloading(u64, u64),
    /// complete and checked: being put in place, no way back from here
    Installing,
    /// saved here and opened; why it was not put in place, when that was tried ("" = it wasn't)
    Done(String, String),
    /// put in place of this program (`set_self_install`); the app restarts
    Installed,
    /// the download page was opened instead (bool = already sent)
    Failed(String, bool),
}

/// Apps that restart themselves after an update call this once: "Install update" then checks the download, puts it in
/// place of the running program and asks for a restart (`restart_wanted`, `relaunch`). Anything that fails falls back
/// to opening the downloaded file. Off by default.
pub fn set_self_install(on: bool) {
    SELF_INSTALL.store(on, std::sync::atomic::Ordering::Relaxed);
    #[cfg(not(target_arch = "wasm32"))]
    if on {
        selfupdate::tidy();
    }
}
/// Does "Install update" replace the program in place? Not for one installed from the .deb: root owns it, so the
/// next .deb is downloaded and shown, and the box must not promise more (it said "installs it and restarts", then
/// tried to unpack the .deb as a tar; seen with GSketch 0.1.45, 2026-12-24).
fn self_installs() -> bool {
    SELF_INSTALL.load(std::sync::atomic::Ordering::Relaxed) && !asset_suffix().ends_with(".deb")
}

static SELF_INSTALL: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static RESTART: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// what to start when the app quits after an update
static RELAUNCH: Mutex<Option<std::path::PathBuf>> = Mutex::new(None);
/// the newest release's SHA256SUMS.txt
static SUMS: Mutex<Option<String>> = Mutex::new(None);

/// true once after an update was put in place: the app should quit now (asking about unsaved work as usual) and call
/// `relaunch` as it goes.
pub fn restart_wanted() -> bool {
    RESTART.swap(false, std::sync::atomic::Ordering::Relaxed)
}

/// Call right before the app quits: starts the updated program when an update was installed in this run.
/// ponytail: a quit cancelled after the update still restarts the app at its next quit; a timestamp if that annoys
pub fn relaunch() {
    #[cfg(not(target_arch = "wasm32"))]
    if let Some(p) = RELAUNCH.lock().ok().and_then(|mut r| r.take()) {
        let _ = if cfg!(target_os = "macos") { std::process::Command::new("open").arg("-n").arg(&p).spawn() } else { crate::softgl::clean(&mut std::process::Command::new(&p)).spawn() };
    }
}

/// The site's download page: "Install update" falls back to it when the direct download doesn't work.
pub fn set_download_page(url: &'static str) {
    let _ = PAGE.set(url);
}

/// The end of this computer's file name in a release (GCarve-0.1.2-macOS.dmg, …-Windows-x64.zip, …-Linux-aarch64.tar.gz).
fn asset_suffix() -> &'static str {
    if cfg!(target_os = "macos") {
        "-macOS.dmg"
    } else if cfg!(all(windows, target_vendor = "win7", target_arch = "x86")) {
        "-Windows-win7-x86.zip"
    } else if cfg!(all(windows, target_vendor = "win7")) {
        "-Windows-win7-x64.zip"
    } else if cfg!(windows) {
        "-Windows-x64.zip"
    } else if cfg!(target_os = "linux") && std::env::current_exe().is_ok_and(|p| p.starts_with("/usr/bin")) {
        // installed from the .deb: the next .deb is downloaded and its folder shown (root owns the program)
        if cfg!(target_arch = "aarch64") { "-Linux-aarch64.deb" } else { "-Linux-x86_64.deb" }
    } else if cfg!(target_arch = "aarch64") {
        "-Linux-aarch64.tar.gz"
    } else {
        "-Linux-x86_64.tar.gz"
    }
}

/// The release file for `suffix` in a GitHub releases/latest answer (only github.com links).
fn pick_asset(release: &serde_json::Value, suffix: &str) -> Option<String> {
    release["assets"].as_array()?.iter().find(|a| a["name"].as_str().is_some_and(|n| n.ends_with(suffix)))?["browser_download_url"]
        .as_str()
        .filter(|u| u.starts_with("https://github.com/"))
        .map(str::to_string)
}

/// `pick_asset` with the size and the SHA-256 GitHub lists for that file
#[cfg(not(target_arch = "wasm32"))]
fn asset(release: &serde_json::Value, suffix: &str) -> Option<crate::download::Asset> {
    let url = pick_asset(release, suffix)?;
    let a = release["assets"].as_array()?.iter().find(|a| a["browser_download_url"] == url.as_str())?;
    let sha256 = a["digest"].as_str().and_then(|d| d.strip_prefix("sha256:")).unwrap_or("").to_lowercase();
    Some(crate::download::Asset { size: a["size"].as_u64().unwrap_or(0), sha256, url })
}

/// `repo` = "owner/name" on GitHub that holds the public releases; `version` = the running program's version.
pub fn init(repo: &'static str, version: &'static str) {
    #[cfg(not(target_arch = "wasm32"))]
    let version = std::env::var("GCARVE_VERSION").map_or(version, |v| Box::leak(v.into_boxed_str())); // dev: pretend to be an older build
    let _ = INFO.set((repo, version));
}

fn parse(v: &str) -> Vec<u32> {
    v.trim().trim_start_matches('v').split('.').map(|p| p.parse().unwrap_or(0)).collect()
}

pub fn version() -> &'static str {
    INFO.get().map_or(env!("CARGO_PKG_VERSION"), |i| i.1)
}

/// The newest version's number and page when it is newer than this program.
pub fn available() -> Option<(String, String)> {
    NEWEST.lock().ok()?.clone().filter(|(v, _)| parse(v) > parse(version()))
}

/// The version in a release text's `<!-- urgent-since: 0.4.40 -->` line (app standard §5). A line that can't be read = none.
fn urgent_since(body: &str) -> Option<&str> {
    let v = body.split_once("<!-- urgent-since:")?.1.split_once("-->")?.0.trim();
    (v.split('.').count() == 3 && v.split('.').all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()) && p.parse::<u32>().is_ok())).then_some(v)
}

/// This program is older than the newest release's urgent version: the update box opens by itself.
fn urgent(running: &str, since: Option<&str>) -> bool {
    since.is_some_and(|v| parse(running) < parse(v))
}

/// The available update is urgent for this program (false until the release check has answered): for apps with update
/// boxes of their own, which open by themselves only then.
pub fn is_urgent() -> bool {
    urgent(version(), URGENT.lock().ok().and_then(|u| u.clone()).as_deref())
}

/// The mode bar's "Update <App>" button, the same in every app (GWorkshop app standard, top bar): drawn only on the
/// desktop while a newer release is out. True when pressed: the caller opens the update box (`Help::open_update`).
pub fn bar_button(ui: &mut egui::Ui) -> bool {
    if Cloud::web() || available().is_none() {
        return false;
    }
    let text = i18n::tf("Update {app}", &[("app", &crate::store::app())]);
    // a solid button, not a quiet link (owner 2026-12-16: an update must be very apparent)
    ui.add(egui::Button::new(egui::RichText::new(text).strong().color(crate::theme::ON_ACCENT)).fill(crate::theme::accent())).clicked()
}

/// Dev / screenshots: behave as if `v` (at `url`) were the newest release.
pub fn pretend_newest(v: &str, url: &str) {
    *NEWEST.lock().unwrap() = Some((v.to_string(), url.to_string()));
}

/// Ask GitHub for the newest release (desktop only); repaints when the answer lands. Cheap to call again ("Check again").
pub fn check(ctx: &egui::Context) {
    #[cfg(not(target_arch = "wasm32"))]
    if let Some((repo, _)) = INFO.get() {
        let ctx = ctx.clone();
        let mut req = ehttp::Request::get(format!("https://api.github.com/repos/{repo}/releases/latest"));
        req.headers.insert("User-Agent", crate::i18n::t("GCarve"));
        ehttp::fetch(req, move |r| {
            let j = r.ok().filter(|r| r.ok).and_then(|r| serde_json::from_slice::<serde_json::Value>(&r.bytes).ok());
            let tag = j.as_ref().and_then(|j| j["tag_name"].as_str()).filter(|t| t.len() <= 20);
            if let (Some(t), Some(u)) = (tag, j.as_ref().and_then(|j| j["html_url"].as_str()).filter(|u| u.starts_with("https://github.com/"))) {
                // before NEWEST: the next frame may already look at both
                *URGENT.lock().unwrap() = j.as_ref().and_then(|j| j["body"].as_str()).and_then(urgent_since).map(str::to_string);
                *NEWEST.lock().unwrap() = Some((t.trim_start_matches('v').to_string(), u.to_string()));
                *ASSET.lock().unwrap() = j.as_ref().and_then(|j| asset(j, asset_suffix()));
                *SUMS.lock().unwrap() = j.as_ref().and_then(|j| pick_asset(j, "SHA256SUMS.txt"));
            } else {
                *FAILED.lock().unwrap() = true;
            }
            ctx.request_repaint();
        });
    }
    #[cfg(target_arch = "wasm32")]
    let _ = ctx;
}

/// The new version's files are being put in place: a quit now would leave half a program (the app waits)
pub fn installing() -> bool {
    INSTALLING.load(std::sync::atomic::Ordering::Relaxed)
}
static INSTALLING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Cancel: the download ends at once for the person; what has arrived is kept for the next try.
fn cancel_update() {
    let mut u = UPDATE.lock().unwrap();
    if matches!(*u, Upd::Downloading(..)) {
        TRY.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        *u = Upd::Idle;
    }
}

/// Download the newest file for this computer into Downloads, check it, and put it in place of this program or open it
/// (macOS mounts the .dmg, Windows shows the zip, Linux the folder). Any failure → `Upd::Failed`, and the dialog opens the
/// download page instead. Pressed again while it runs: nothing.
#[cfg(not(target_arch = "wasm32"))]
fn update_now(ctx: &egui::Context) {
    use std::sync::atomic::Ordering::Relaxed;
    if crate::store::frozen() {
        return;
    }
    let file = ASSET.lock().unwrap().clone();
    let mut u = UPDATE.lock().unwrap();
    if matches!(*u, Upd::Downloading(..) | Upd::Installing | Upd::Installed) {
        return;
    }
    let Some(file) = file else {
        *u = Upd::Failed(crate::i18n::t("No file for this computer in the release.").into(), false);
        return;
    };
    let me = TRY.fetch_add(1, Relaxed) + 1;
    *u = Upd::Downloading(0, file.size);
    drop(u);
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        // a cancelled one lets go of it at its next step; wait for that, so nothing that arrived is lost
        let mut part = PART.lock().unwrap_or_else(|e| e.into_inner());
        if part.0 != file.url {
            *part = (file.url.clone(), Vec::new());
        }
        let mut told = std::time::Instant::now();
        let res = crate::download::fetch(&file, &mut part.1, &crate::download::PACE, &mut |n, all| {
            let mut u = UPDATE.lock().unwrap();
            if TRY.load(Relaxed) != me {
                return false;
            }
            *u = Upd::Downloading(n, all);
            if told.elapsed().as_millis() > 100 {
                told = std::time::Instant::now();
                ctx.request_repaint();
            }
            true
        });
        {
            let mut u = UPDATE.lock().unwrap();
            if TRY.load(Relaxed) != me {
                return; // cancelled, even if it was just complete
            }
            if res.is_ok() {
                INSTALLING.store(true, Relaxed);
                *u = Upd::Installing;
            }
        }
        ctx.request_repaint();
        let res = res.and_then(|()| put_in_place(&file.url, &std::mem::take(&mut part.1)));
        drop(part);
        INSTALLING.store(false, Relaxed);
        *UPDATE.lock().unwrap() = match res {
            Ok((p, _)) if p.is_empty() => Upd::Installed,
            Ok((p, why)) => Upd::Done(p, why),
            Err(e) => Upd::Failed(e, false),
        };
        ctx.request_repaint();
    });
}

/// The complete file: kept in Downloads, installed ("" = done, a restart is asked for) or opened (its path, and why it
/// could not be installed)
#[cfg(not(target_arch = "wasm32"))]
fn put_in_place(url: &str, bytes: &[u8]) -> Result<(String, String), String> {
    if bytes.len() < 1_000_000 {
        return Err("download failed".into());
    }
    let name = url.rsplit('/').next().unwrap_or("update").to_string();
    let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(std::path::PathBuf::from);
    let dir = home.map(|h| h.join("Downloads")).filter(|d| d.is_dir()).unwrap_or_else(std::env::temp_dir);
    let path = dir.join(&name);
    std::fs::write(&path, bytes).map_err(|e| e.to_string())?;
    let mut why = String::new();
    if self_installs() {
        // checked against the release's checksums, then put in place of this program; any failure = the old way
        let sums = SUMS.lock().ok().and_then(|s| s.clone());
        match selfupdate::checked(bytes, &name, sums.as_deref()).and_then(|()| selfupdate::install(&path, bytes)) {
            Ok(start) => {
                *RELAUNCH.lock().unwrap() = Some(start);
                RESTART.store(true, std::sync::atomic::Ordering::Relaxed);
                return Ok(Default::default());
            }
            // not the file we released: never opened with "install this" beside it
            Err(e) if e == selfupdate::WRONG_SUM || e == selfupdate::WRONG_TEAM => {
                let _ = std::fs::remove_file(&path);
                return Err(e);
            }
            Err(e) => {
                eprintln!("self-update: {e}");
                why = e;
            }
        }
    }
    let target = if cfg!(target_os = "linux") { dir.clone() } else { path.clone() };
    let opener = if cfg!(target_os = "macos") { "open" } else if cfg!(windows) { "explorer" } else { "xdg-open" };
    std::process::Command::new(opener).arg(&target).spawn().map_err(|e| e.to_string())?;
    Ok((path.display().to_string(), why))
}

/// A message in a plain system box, for when there is no window of ours to say it in (Windows: a GUI program has no
/// console, so a start that fails would otherwise just do nothing; elsewhere it goes to the terminal). Never shown
/// in automated runs (`store::frozen`, screenshots).
#[cfg(not(target_arch = "wasm32"))]
pub fn system_message(text: &str) {
    eprintln!("{text}");
    #[cfg(windows)]
    if !(crate::store::frozen() || std::env::var_os("GCARVE_SHOT").is_some() || std::env::var_os("GCARVE_NO_BOX").is_some()) {
        #[link(name = "user32")]
        extern "system" {
            fn MessageBoxW(hwnd: *mut core::ffi::c_void, text: *const u16, caption: *const u16, kind: u32) -> i32;
        }
        let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
        let (t, c) = (wide(text), wide(&crate::store::app()));
        // MB_OK | MB_ICONERROR | MB_SETFOREGROUND
        unsafe { MessageBoxW(std::ptr::null_mut(), t.as_ptr(), c.as_ptr(), 0x10 | 0x10000) };
    }
}

/// The window could not be opened (`eframe::run_native` came back with an error): say so and why, keep the error
/// in the config folder (`start-error.txt`) for a support mail. Shared by the apps' `main`.
#[cfg(not(target_arch = "wasm32"))]
pub fn start_failed(error: &str) {
    crate::store::save("start-error.txt", &format!("v{} {}: {error}", version(), std::env::consts::OS));
    i18n::init(); // the app sets the language once its window is up: not yet here
    let app = crate::store::app();
    system_message(&format!(
        "{}\n\n{}\n\n{}",
        i18n::tf("{app} could not open its window.", &[("app", &app)]),
        i18n::tf("This usually means the graphics driver is missing or too old ({app} needs OpenGL 2). Update the graphics driver, or use {app} in your browser. If it keeps happening, send us this message:", &[("app", &app)]),
        error
    ));
}

/// The program is going down on an error (the panic hook): on Windows the window just vanishes, so say what happened.
#[cfg(not(target_arch = "wasm32"))]
pub fn stopped() {
    if cfg!(windows) {
        system_message(&i18n::tf("{app} stopped unexpectedly. Start it again and it will offer to send us a report.", &[("app", &crate::store::app())]));
    }
}

/// The dialogs behind the three Help items.
#[derive(Default)]
pub struct Help {
    report: Option<Report>,
    /// a report is on its way (true: a crash's), whether its window is still open or not
    under_way: Option<bool>,
    pub update_open: bool,
    told: bool,
    told_dev: bool,
}

struct Report {
    title: &'static str,
    /// what the app sends along (the error, or the crash), shown read-only and added to the message
    attached: String,
    /// a crash from the last run: say so, and "Don't send" closes it for good
    crash: bool,
    kind: &'static str,
    subject: String,
    body: String,
    email: String,
    sending: bool,
    result: Option<Result<String, String>>,
}

impl Help {
    /// kind: "bug" | "suggestion" | "question"
    pub fn open_report(&mut self, cloud: &Cloud, kind: &'static str) {
        let title = if kind == "bug" { crate::i18n::t("Report a bug") } else { crate::i18n::t("Request a change") };
        self.report = Some(Report { title, attached: String::new(), crash: false, kind, subject: String::new(), body: String::new(), email: cloud.user.as_ref().map(|u| u.email.clone()).unwrap_or_default(), sending: false, result: None });
    }

    /// "Report this": the report form with the problem attached (`crash` = the last run ended in a crash).
    pub fn open_problem(&mut self, cloud: &Cloud, problem: &str, crash: bool) {
        let app = crate::store::app();
        let first = problem.lines().next().unwrap_or("").trim();
        let subject = if crash { format!("{app} closed unexpectedly") } else { format!("Problem: {}", first.chars().take(70).collect::<String>()) };
        let title = if crash { crate::i18n::t("Sorry, it stopped last time") } else { crate::i18n::t("Report this problem") };
        self.report = Some(Report { title, attached: problem.trim().to_string(), crash, kind: "bug", subject, body: String::new(), email: cloud.user.as_ref().map(|u| u.email.clone()).unwrap_or_default(), sending: false, result: None });
        forget_problem();
    }

    pub fn open_update(&mut self, ctx: &egui::Context) {
        self.update_open = true;
        *FAILED.lock().unwrap() = false;
        check(ctx);
    }

    /// Reply::RequestSent
    pub fn on_reply(&mut self, r: Result<i64, String>) {
        if self.under_way.take() == Some(true) && r.is_ok() {
            crate::store::remove("crash.txt");
        }
        // (another report may be open by now: its words stay)
        if let Some(d) = self.report.as_mut().filter(|d| d.sending) {
            d.sending = false;
            // sent without an address (owner 2026-12-15: a report may go without one): nothing can come back
            let anon = d.email.trim().is_empty();
            d.result = Some(r.map(|id| if anon { i18n::tf("Sent (#{id}). Thanks!", &[("id", &id)]) } else { i18n::tf("Sent (#{id}). Thanks! The answer comes by email and on your account page.", &[("id", &id)]) }));
            if matches!(d.result, Some(Ok(_))) {
                d.subject.clear();
                d.body.clear();
            }
        }
    }

    /// Call once per frame. `quiet` = no start-up check (screenshots, local testing); returns a one-line notice the first
    /// time a newer version is known.
    pub fn ui(&mut self, ctx: &egui::Context, cloud: &mut Cloud, quiet: bool) -> Option<String> {
        // no connection, or the sign-in has run out: those answers are not a report's, and Send stayed grey for good
        if self.under_way.is_some() && cloud.busy == 0 {
            let why = if cloud.error.is_empty() { i18n::t("Not sent: no answer from the server. Your words are still here.").to_string() } else { cloud.error.clone() };
            self.on_reply(Err(why));
        }
        static STARTED: OnceLock<()> = OnceLock::new();
        if !quiet && !Cloud::web() && STARTED.set(()).is_ok() {
            check(ctx);
        }
        static CRASH: OnceLock<()> = OnceLock::new();
        if !quiet && CRASH_OFFER.load(std::sync::atomic::Ordering::Relaxed) && CRASH.set(()).is_ok() {
            if let Some(c) = crate::store::load("crash.txt").filter(|c| !c.trim().is_empty()) {
                self.open_problem(cloud, &c, true);
            }
        }
        self.report_ui(ctx, cloud);
        self.update_ui(ctx);
        if !self.told && !quiet {
            if let Some((v, _)) = available() {
                self.told = true;
                // the box opens by itself only for an urgent update, once per start (owner 2026-12-22); the bar button always
                // shows. Not in the UI tests, which share one process. |=: a box the user opened stays open
                self.update_open |= !crate::store::frozen() && is_urgent();
                return Some(format!("{} {v} is available: Help › Check for Updates", crate::store::app()));
            }
        }
        None
    }

    fn report_ui(&mut self, ctx: &egui::Context, cloud: &mut Cloud) {
        let Some(d) = &mut self.report else { return };
        let mut open = true;
        let signed_in = cloud.user.is_some();
        let app = crate::store::app();
        widgets::Dialog::new(d.title).id("report").open(&mut open).close_footer().width(460.0).show(ctx, |ui| {
            let intro = if d.crash {
                format!("{app} hit a problem and closed last time. Telling us what you were doing helps us fix it: the technical details below go with it.")
            } else if !d.attached.is_empty() {
                i18n::tf("Tell us what you were doing when this happened. It goes straight to the people building {app}, with the details below, the version and the system.", &[("app", &app)])
            } else {
                i18n::tf("Report a problem, ask for a feature or ask a question. It goes straight to the people building {app}. The version and system are added for you.", &[("app", &app)])
            };
            ui.add(egui::Label::new(RichText::new(intro).small().color(theme::text_dim())).wrap());
            // (typed while it is on its way, the words were gone with the answer)
            let sending = d.sending;
            ui.add_enabled_ui(!sending, |ui| egui::Grid::new("req").num_columns(2).spacing([12.0, 8.0]).show(ui, |ui| {
                ui.label(crate::i18n::t("Type"));
                let items = [("bug", crate::i18n::t("Problem / bug")), ("suggestion", crate::i18n::t("Feature or change")), ("question", crate::i18n::t("Question"))];
                widgets::combo_box("req-kind").selected_text(items.iter().find(|i| i.0 == d.kind).map_or("", |i| i.1)).width(220.0).show_ui(ui, |ui| {
                    for (v, l) in items {
                        ui.selectable_value(&mut d.kind, v, l);
                    }
                });
                ui.end_row();
                ui.label(crate::i18n::t("Summary"));
                ui.add(widgets::field(&mut d.subject).desired_width(330.0).hint_text(crate::i18n::t("e.g. Export stops at 50%")));
                ui.end_row();
                ui.label(crate::i18n::t("Details"));
                ui.add(egui::TextEdit::multiline(&mut d.body).desired_width(330.0).desired_rows(if d.attached.is_empty() { 6 } else { 4 }).hint_text(if d.attached.is_empty() { crate::i18n::t("What happened, and what did you expect? Steps to reproduce help a lot.") } else { crate::i18n::t("What were you doing? (optional, but it helps a lot)") }));
                ui.end_row();
                if !d.attached.is_empty() {
                    ui.label(crate::i18n::t("Sent along"));
                    egui::ScrollArea::vertical().id_salt("attached").max_height(90.0).show(ui, |ui| {
                        ui.add(egui::Label::new(RichText::new(&d.attached).monospace().small().color(theme::text_dim())).wrap());
                    });
                    ui.end_row();
                }
                if !signed_in {
                    ui.label(crate::i18n::t("Your email"));
                    ui.add(widgets::field(&mut d.email).desired_width(330.0).hint_text(crate::i18n::t("optional, so we can answer")));
                    ui.end_row();
                }
            }));
            // with the problem attached the note is optional (the server wants a few words: the details count)
            let ok = (d.body.trim().len() >= 5 || !d.attached.is_empty()) && (signed_in || d.email.trim().is_empty() || d.email.contains('@'));
            ui.horizontal(|ui| {
                if ui.add_enabled(ok && self.under_way.is_none(), egui::Button::new(if d.sending { crate::i18n::t("Sending…") } else { crate::i18n::t("Send") })).clicked() {
                    (d.sending, self.under_way) = (true, Some(d.crash));
                    d.result = None;
                    let sys = format!("\n\n— {app} {} · {} {}{}", version(), std::env::consts::OS, std::env::consts::ARCH, if Cloud::web() { crate::i18n::t(" · web") } else { "" });
                    let note = if d.body.trim().is_empty() { crate::i18n::t("(no note)") } else { d.body.trim() };
                    let details = if d.attached.is_empty() { String::new() } else { format!("\n\nDetails:\n{}", d.attached) };
                    cloud.send_request(ctx, d.kind, d.subject.trim(), &format!("{note}{details}{sys}"), d.email.trim());
                }
                if signed_in && ui.link(crate::i18n::t("Your requests and answers")).clicked() {
                    cloud.open_web(ctx, "/dashboard/");
                }
            });
            match &d.result {
                Some(Ok(t)) => {
                    ui.label(RichText::new(t).color(theme::mode_simulate()));
                }
                Some(Err(e)) => {
                    ui.label(RichText::new(e).color(theme::danger()));
                }
                None => {}
            }
        });
        if !open {
            if self.report.as_ref().is_some_and(|d| d.crash && !d.sending) {
                crate::store::remove("crash.txt"); // dismissed: don't ask again for that crash
            }
            self.report = None;
        }
    }

    fn update_ui(&mut self, ctx: &egui::Context) {
        if !self.update_open {
            return;
        }
        let app = crate::store::app();
        let newest = NEWEST.lock().ok().and_then(|n| n.clone());
        let failed = FAILED.lock().map(|f| *f).unwrap_or(false);
        // GWorkshop app standard, updates: "Update <App>" while one is out
        let title = if available().is_some() { i18n::tf("Update {app}", &[("app", &app)]) } else { crate::i18n::t("Check for updates").to_string() };
        widgets::Dialog::new(title).id("update").open(&mut self.update_open).close_footer().width(380.0).show(ctx, |ui| {
            ui.label(i18n::tf("You have {app} {version}.", &[("app", &app), ("version", &(version()))]));
            match (&newest, available()) {
                (_, Some((v, url))) => {
                    ui.label(RichText::new(format!("{app} {v} is available.")).color(theme::accent()));
                    let page = PAGE.get().map_or(url.as_str(), |p| p);
                    let state = UPDATE.lock().map(|u| u.clone()).unwrap_or(Upd::Idle);
                    match state {
                        #[cfg(not(target_arch = "wasm32"))]
                        Upd::Idle if std::env::var("GCARVE_UPDATE_NOW").is_ok() && !self.told_dev => {
                            // dev: press Install update at once; a URL value replaces the file's link (a bad one tests the fallback)
                            self.told_dev = true;
                            if let Ok(u) = std::env::var("GCARVE_UPDATE_NOW").map(|u| u.trim().to_string()).and_then(|u| if u.starts_with("http") { Ok(u) } else { Err(std::env::VarError::NotPresent) }) {
                                *ASSET.lock().unwrap() = Some(crate::download::Asset { url: u, ..Default::default() });
                            }
                            update_now(ctx);
                        }
                        Upd::Idle => {
                            let how = if self_installs() {
                                i18n::tf("Install update downloads it, installs it and restarts {app}. Your projects and settings stay.", &[("app", &app)])
                            } else {
                                crate::i18n::t("Install update downloads it and opens it; then quit this one and install it over it. Your projects and settings stay.").to_string()
                            };
                            ui.label(RichText::new(how).small().color(theme::text_dim()));
                            ui.horizontal(|ui| {
                                #[cfg(not(target_arch = "wasm32"))]
                                if ui.add(widgets::Button::new(crate::i18n::t("Install update")).primary(true)).clicked() {
                                    update_now(ctx);
                                }
                                if ui.button(crate::i18n::t("Download page")).clicked() {
                                    ctx.open_url(egui::OpenUrl::new_tab(page));
                                }
                            });
                        }
                        Upd::Downloading(got, all) => {
                            ui.label(crate::i18n::tf("Downloading {app} {v}…", &[("app", &app), ("v", &v)]));
                            let mb = |n: u64| format!("{:.1}", n as f64 / 1e6);
                            let part = if all > 0 { got as f32 / all as f32 } else { 0.0 };
                            let text = if all > 0 { format!("{} / {} MB", mb(got), mb(all)) } else { format!("{} MB", mb(got)) };
                            ui.add(egui::ProgressBar::new(part).desired_width(ui.available_width().min(320.0)).text(text).fill(theme::accent()));
                            if ui.button(crate::i18n::t("Cancel")).clicked() {
                                cancel_update();
                            }
                        }
                        Upd::Installing => {
                            ui.horizontal(|ui| {
                                ui.spinner();
                                ui.label(crate::i18n::tf("Installing {app} {v}…", &[("app", &app), ("v", &v)]));
                            });
                        }
                        Upd::Installed => {
                            ui.label(RichText::new(i18n::tf("{app} {v} is installed. Restart to use it.", &[("app", &app), ("v", &v)])).color(theme::mode_simulate()));
                        }
                        Upd::Done(path, why) => {
                            if !why.is_empty() {
                                ui.label(RichText::new(i18n::tf("{app} couldn't install the update by itself ({e}). This version is unchanged.", &[("app", &app), ("e", &why)])).color(theme::danger()));
                            }
                            ui.label(RichText::new(crate::i18n::tf("Downloaded to {path}", &[("path", &path)])).small().color(theme::text_dim()));
                            let how = if cfg!(target_os = "macos") {
                                i18n::tf("Quit {app}, then drag {app} from the window that opened onto Applications and choose Replace.", &[("app", &app)])
                            } else if cfg!(windows) {
                                i18n::tf("Quit {app}, then copy the files from the zip that opened over your {app} folder.", &[("app", &app)])
                            } else if path.ends_with(".deb") {
                                i18n::tf("Quit {app}, then open that file to install it (or run: sudo apt install \"{path}\").", &[("app", &app), ("path", &path)])
                            } else {
                                i18n::tf("Quit {app}, then unpack the file and run ./install.sh (or ./gcarve) from it.", &[("app", &app)])
                            };
                            ui.label(how);
                            if ui.button(crate::i18n::t("Didn't open? Download page")).clicked() {
                                ctx.open_url(egui::OpenUrl::new_tab(page));
                            }
                        }
                        Upd::Failed(e, sent) => {
                            if !sent {
                                ctx.open_url(egui::OpenUrl::new_tab(page)); // the fallback: the download page in the browser
                                *UPDATE.lock().unwrap() = Upd::Failed(e.clone(), true);
                            }
                            ui.label(RichText::new(i18n::tf("The update couldn't be downloaded here ({e}). The download page opened in your browser: get {app} {v} there.", &[("e", &e), ("app", &app), ("v", &v)])).color(theme::danger()));
                            ui.horizontal(|ui| {
                                #[cfg(not(target_arch = "wasm32"))]
                                if ui.button(crate::i18n::t("Try again")).clicked() {
                                    update_now(ctx); // goes on where it stopped
                                }
                                if ui.button(crate::i18n::t("Open the download page again")).clicked() {
                                    ctx.open_url(egui::OpenUrl::new_tab(page));
                                }
                            });
                        }
                    }
                }
                (Some(_), None) => {
                    ui.label(RichText::new(crate::i18n::t("You have the newest version.")).color(theme::mode_simulate()));
                }
                (None, _) if failed => {
                    ui.label(RichText::new(crate::i18n::t("Could not reach the update server. Check your internet connection and try again.")).color(theme::danger()));
                }
                _ => {
                    ui.label(crate::i18n::t("Checking…"));
                }
            }
            let busy = matches!(*UPDATE.lock().unwrap(), Upd::Downloading(..) | Upd::Installing);
            if !busy && ui.button(crate::i18n::t("Check again")).clicked() {
                *FAILED.lock().unwrap() = false;
                *NEWEST.lock().unwrap() = None;
                check(ctx);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn only_an_urgent_update_opens_its_box() {
        use super::{urgent, urgent_since};
        let since = urgent_since("Safety\r\n- a fix\r\n\r\n<!-- urgent-since: 0.1.79 -->\r\n");
        assert_eq!(since, Some("0.1.79"));
        assert!(urgent("0.1.78", since) && urgent("0.1.9", since), "older");
        assert!(!urgent("0.1.79", since), "equal");
        assert!(!urgent("0.1.80", since) && !urgent("0.2.0", since), "newer");
        assert!(!urgent("0.1.1", urgent_since("Just new features")), "no line");
        for bad in ["<!-- urgent-since: -->", "<!-- urgent-since: soon -->", "<!-- urgent-since: 0.1.x -->", "<!-- urgent-since: 0.1 -->", "<!-- urgent-since: 0.1.99999999999 -->", "<!-- urgent-since: 0.1.79"] {
            assert_eq!(urgent_since(bad), None, "{bad}");
        }
    }

    /// A repository moved on GitHub answers its old addresses with a 301, then GitHub's usual 302 to the file. The
    /// two requests of the updater (the release check and the download, both `ehttp` gets with our User-Agent, as
    /// in `check` and `update_now`) must still get the JSON and the file, and what they read from the answer must
    /// pass the same filters. Needs the network: `cargo test -p gcarve-ui moved_repository -- --ignored --nocapture`
    /// (GCARVE_MOVED_API / GCARVE_MOVED_ZIP override the pilot repository's addresses).
    #[test]
    #[ignore]
    fn a_moved_repositorys_redirects_are_followed() {
        let get = |url: &str| {
            let mut req = ehttp::Request::get(url);
            req.headers.insert("User-Agent", crate::i18n::t("GCarve"));
            ehttp::fetch_blocking(&req).expect("an answer")
        };
        // (the pilot's one release is a pre-release, so /releases, an array, stands in for /releases/latest)
        let api = std::env::var("GCARVE_MOVED_API").unwrap_or("https://api.github.com/repos/fillinthe/unreal-videoshare/releases".into());
        let r = get(&api);
        let j: serde_json::Value = serde_json::from_slice(&r.bytes).expect("JSON");
        let j = if j.is_array() { j[0].clone() } else { j };
        println!("release check {api}: status {} ended at {} tag {} html_url {}", r.status, r.url, j["tag_name"], j["html_url"]);
        assert!(r.ok && j["tag_name"].as_str().is_some_and(|t| t.len() <= 20) && j["html_url"].as_str().is_some_and(|u| u.starts_with("https://github.com/")));
        let asset = super::pick_asset(&j, ".zip").expect("the release's file passes the github.com filter");
        println!("asset the release names: {asset}");
        // the old address of the file, as an app that learned it before the move would ask for it
        let zip = std::env::var("GCARVE_MOVED_ZIP").unwrap_or("https://github.com/fillinthe/unreal-videoshare/releases/download/v0.2.0/VideoShare-0.2.0.zip".into());
        for url in [zip, asset] {
            let r = get(&url);
            println!("download {url}: status {} ok {} {} bytes, ended at {}", r.status, r.ok, r.bytes.len(), r.url);
            assert!(r.ok && r.bytes.len() > 1000 && r.bytes.starts_with(b"PK"), "a zip came back");
        }
    }

    /// `cargo test -p gcarve-ui live_update -- --ignored`: a 0.1.0 build must see the real newest release.
    #[test]
    #[ignore]
    fn live_update_check_finds_a_newer_release() {
        super::init("gworkshopapps/gcarve", "0.1.0");
        super::check(&super::egui::Context::default());
        for _ in 0..100 {
            if let Some((v, url)) = super::available() {
                assert!(super::parse(&v) > super::parse("0.1.0") && url.starts_with("https://github.com/gworkshopapps/gcarve/"));
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        panic!("no answer from GitHub in 10 s");
    }

    #[test]
    fn the_release_file_for_each_computer_is_found() {
        let j = serde_json::json!({"assets": [
            {"name": "GCarve-0.1.2-macOS.dmg", "browser_download_url": "https://github.com/x/y/releases/download/v0.1.2/GCarve-0.1.2-macOS.dmg"},
            {"name": "GCarve-0.1.2-Windows-x64.zip", "browser_download_url": "https://github.com/x/y/releases/download/v0.1.2/GCarve-0.1.2-Windows-x64.zip"},
            {"name": "GCarve-0.1.2-Windows-win7-x64.zip", "browser_download_url": "https://github.com/x/y/releases/download/v0.1.2/GCarve-0.1.2-Windows-win7-x64.zip"},
            {"name": "evil-Linux-x86_64.tar.gz", "browser_download_url": "https://evil.example/x.tar.gz"}]});
        assert!(super::pick_asset(&j, "-Windows-x64.zip").unwrap().ends_with("GCarve-0.1.2-Windows-x64.zip"));
        assert!(super::pick_asset(&j, "-Windows-win7-x64.zip").unwrap().ends_with("win7-x64.zip"));
        assert!(super::pick_asset(&j, "-Linux-x86_64.tar.gz").is_none(), "only github.com links");
        assert!(super::pick_asset(&j, super::asset_suffix()).is_some() || !cfg!(target_os = "macos"));
    }

    #[test]
    fn versions_compare_by_number() {
        assert!(super::parse("v0.10.0") > super::parse("0.9.3"));
        assert!(super::parse("0.1.1") > super::parse("0.1.0"));
        assert!(super::parse("0.1.0") <= super::parse("0.1.0"));
    }

    /// The answer to a report that was closed: the next one's words are not its own.
    #[test]
    fn an_answer_leaves_another_report_alone() {
        let mut h = super::Help::default();
        let cloud = crate::cloud::Cloud::new();
        h.open_problem(&cloud, "x", false);
        h.report.as_mut().unwrap().body = "typed".into();
        h.on_reply(Ok(1));
        assert_eq!(h.report.as_ref().unwrap().body, "typed");
        h.report.as_mut().unwrap().sending = true;
        h.on_reply(Ok(2));
        assert!(h.report.as_ref().unwrap().body.is_empty());
        // a crash's window closed while it was on its way: it arrived, so it isn't offered again
        crate::store::in_memory();
        crate::store::save("crash.txt", "x");
        (h.report, h.under_way) = (None, Some(true));
        h.on_reply(Err("no connection".into()));
        assert!(crate::store::load("crash.txt").is_some());
        h.under_way = Some(true);
        h.on_reply(Ok(3));
        assert!(crate::store::load("crash.txt").is_none());
    }

    /// Anybody can sign with our team's name in it; only Apple's certificate proves it.
    #[test]
    #[cfg(target_os = "macos")]
    fn an_app_that_only_claims_our_team_is_refused() {
        let f = std::env::temp_dir().join(format!("gc-sign-{}", std::process::id()));
        std::fs::copy("/bin/echo", &f).unwrap();
        let ok = std::process::Command::new("codesign").args(["-f", "-s", "-", "--team-identifier", "84BQNM2S7G"]).arg(&f).status().is_ok_and(|s| s.success());
        let r = super::selfupdate::by_team(&f, "84BQNM2S7G");
        let _ = std::fs::remove_file(&f);
        assert!(ok && r == Err(super::selfupdate::WRONG_TEAM.to_string()), "{ok} {r:?}");
    }
}

/// Putting a downloaded release in place of the running program (desktop).
#[cfg(not(target_arch = "wasm32"))]
mod selfupdate {
    use std::path::{Path, PathBuf};

    pub use crate::download::WRONG_SUM;
    pub const WRONG_TEAM: &str = "the update is signed by someone else";

    /// The download matches its line in the release's SHA256SUMS.txt. No checksum file: fine on a Mac (the app's
    /// signature is checked instead), refused elsewhere.
    pub fn checked(bytes: &[u8], name: &str, sums_url: Option<&str>) -> Result<(), String> {
        let Some(url) = sums_url else { return if cfg!(target_os = "macos") { Ok(()) } else { Err("the release has no checksums".into()) } };
        let mut req = ehttp::Request::get(url);
        req.headers.insert("User-Agent", "GCarve");
        let ask = |k: u64| {
            std::thread::sleep(std::time::Duration::from_secs(k));
            ehttp::fetch_blocking(&req).ok().filter(|r| r.ok)
        };
        let sums = (0..3).find_map(ask).map(|r| String::from_utf8_lossy(&r.bytes).to_string()).ok_or("couldn't read the checksums")?;
        check_sum(bytes, name, &sums)
    }

    pub fn check_sum(bytes: &[u8], name: &str, sums: &str) -> Result<(), String> {
        let have = crate::download::sha256(bytes);
        let want = sums.lines().filter_map(|l| l.split_once(char::is_whitespace)).find(|(_, n)| n.trim().trim_start_matches('*') == name).map(|(h, _)| h.trim().to_lowercase());
        match want {
            Some(w) if w == have => Ok(()),
            Some(_) => Err(WRONG_SUM.into()),
            None => Err("no checksum for this file".into()),
        }
    }

    fn run(cmd: &str, args: &[&std::ffi::OsStr]) -> Result<String, String> {
        let o = std::process::Command::new(cmd).args(args).output().map_err(|e| format!("{cmd}: {e}"))?;
        // codesign -dv writes to stderr
        let text = format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
        if o.status.success() { Ok(text) } else { Err(format!("{cmd} failed: {}", text.trim())) }
    }

    #[cfg(target_os = "macos")]
    pub fn by_team(app: &Path, team: &str) -> Result<(), String> {
        let need = format!("=anchor apple generic and certificate leaf[subject.OU] = \"{team}\"");
        run("codesign", &["--verify".as_ref(), "--strict".as_ref(), "-R".as_ref(), need.as_ref(), app.as_os_str()]).map(|_| ()).map_err(|_| WRONG_TEAM.into())
    }

    /// macOS: the .app in the disk image, signed by the same team as this one, swapped in for this bundle.
    #[cfg(target_os = "macos")]
    pub fn install(file: &Path, _bytes: &[u8]) -> Result<PathBuf, String> {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let bundle = exe.ancestors().nth(3).filter(|b| b.extension().is_some_and(|e| e == "app")).ok_or("not running from an app bundle")?.to_path_buf();
        let team = |p: &Path| run("codesign", &["-dv".as_ref(), "--verbose=2".as_ref(), p.as_os_str()]).ok()?.lines().find_map(|l| l.strip_prefix("TeamIdentifier=").map(str::to_string)).filter(|t| t != "not set");
        let mine = team(&bundle).ok_or("this copy isn't signed by its developer")?;
        let mnt = std::env::temp_dir().join(format!("app-update-{}", std::process::id()));
        std::fs::create_dir_all(&mnt).map_err(|e| e.to_string())?;
        run("hdiutil", &["attach".as_ref(), "-nobrowse".as_ref(), "-readonly".as_ref(), "-noautoopen".as_ref(), "-mountpoint".as_ref(), mnt.as_os_str(), file.as_os_str()])?;
        let swap = || -> Result<PathBuf, String> {
            let new = mnt.join(bundle.file_name().ok_or("no bundle name")?);
            if !new.is_dir() {
                return Err("the disk image doesn't hold this app".into());
            }
            run("codesign", &["--verify".as_ref(), "--deep".as_ref(), "--strict".as_ref(), new.as_os_str()])?;
            // signed by Apple's word for it: anybody can write a team's name into a signature of their own
            by_team(&new, &mine)?;
            if team(&new).as_deref() != Some(mine.as_str()) {
                return Err(WRONG_TEAM.into());
            }
            let (stage, old) = (bundle.with_extension("app.update-new"), bundle.with_extension("app.update-old"));
            let _ = std::fs::remove_dir_all(&stage);
            let _ = std::fs::remove_dir_all(&old);
            run("ditto", &[new.as_os_str(), stage.as_os_str()])?;
            std::fs::rename(&bundle, &old).map_err(|e| format!("couldn't move the old app: {e}"))?;
            if let Err(e) = std::fs::rename(&stage, &bundle) {
                let _ = std::fs::rename(&old, &bundle);
                return Err(format!("couldn't put the new app in place: {e}"));
            }
            let _ = std::fs::remove_dir_all(&old);
            Ok(bundle.clone())
        };
        let res = swap();
        let _ = run("hdiutil", &["detach".as_ref(), mnt.as_os_str(), "-force".as_ref()]);
        let _ = std::fs::remove_dir(&mnt);
        if res.is_err() {
            let _ = std::fs::remove_dir_all(bundle.with_extension("app.update-new"));
        }
        res
    }

    /// Windows / Linux: the package's files over the ones beside this program. A file in use can't be overwritten but
    /// can be renamed, so each old file steps aside as `name.old` (removed here on Linux, at the next start on Windows).
    #[cfg(not(target_os = "macos"))]
    pub fn install(file: &Path, bytes: &[u8]) -> Result<PathBuf, String> {
        // the installed program, also when this is the software-rendering copy (softgl.rs): its next start copies the new one
        let exe = crate::softgl::installed().ok_or("no program path")?;
        let dir = exe.parent().ok_or("no program folder")?.to_path_buf();
        let files = if cfg!(windows) { unzip(bytes)? } else { untar(file)? };
        let me = exe.file_name().and_then(|n| n.to_str()).ok_or("no program name")?;
        if !files.iter().any(|(n, _)| n == me) {
            return Err("the package doesn't hold this program".into());
        }
        let names = swap_in(&dir, &files)?;
        // tidy() may only remove what was set aside here: people keep .old files of their own
        crate::store::save("update-old", &names.iter().map(|p| p.display().to_string()).collect::<Vec<_>>().join("\n"));
        if !cfg!(windows) {
            for a in &names {
                let _ = std::fs::remove_file(a);
            }
        }
        Ok(exe)
    }

    /// how long a file someone else holds is waited for
    const HELD: std::time::Duration = std::time::Duration::from_secs(8);

    /// Windows: a virus scanner or a backup that has the file open for a moment makes a rename fail ("used by another
    /// process", 32 / 33, or "access denied", 5; no rename gives these elsewhere): tried again until `HELD`.
    fn patiently(mut f: impl FnMut() -> std::io::Result<()>) -> std::io::Result<()> {
        let t = std::time::Instant::now();
        loop {
            match f() {
                Err(e) if matches!(e.raw_os_error(), Some(5 | 32 | 33)) && t.elapsed() < HELD => std::thread::sleep(std::time::Duration::from_millis(100)),
                r => return r,
            }
        }
    }

    /// `files` (path in `dir`, contents) over the ones in `dir`, all or none. Ok = the old ones that stepped aside.
    #[cfg_attr(target_os = "macos", allow(dead_code))]
    fn swap_in(dir: &Path, files: &[(String, Vec<u8>)]) -> Result<Vec<PathBuf>, String> {
        let mut done: Vec<(PathBuf, Option<PathBuf>)> = Vec::new();
        let put = |done: &mut Vec<(PathBuf, Option<PathBuf>)>| -> Result<(), String> {
            for (rel, data) in files {
                let dest = dir.join(rel);
                // Windows: the folder is the app. Linux: only what is already installed here (~/.local/bin holds just the program)
                if !cfg!(windows) && !dest.exists() {
                    continue;
                }
                // a sample that is there stays as it is: people open the samples, change them and press Save
                if rel.replace('\\', "/").starts_with("samples/") && dest.exists() {
                    continue;
                }
                if let Some(p) = dest.parent() {
                    std::fs::create_dir_all(p).map_err(|e| e.to_string())?;
                }
                // the new file is whole on the disk before the old one steps aside: a stop in between (power, a
                // kill) left no program at all, or half of one
                let fresh = PathBuf::from(format!("{}.new", dest.display()));
                std::fs::write(&fresh, data).map_err(|e| {
                    let _ = std::fs::remove_file(&fresh);
                    format!("couldn't write {rel}: {e}")
                })?;
                let mut aside = None;
                if dest.exists() {
                    if let Ok(m) = std::fs::metadata(&dest) {
                        let _ = std::fs::set_permissions(&fresh, m.permissions());
                    }
                    let old = PathBuf::from(format!("{}.old", dest.display()));
                    let _ = std::fs::remove_file(&old);
                    if let Err(e) = patiently(|| std::fs::rename(&dest, &old)) {
                        let _ = std::fs::remove_file(&fresh);
                        return Err(format!("couldn't replace {rel}: {e}"));
                    }
                    aside = Some(old);
                }
                done.push((dest.clone(), aside));
                patiently(|| std::fs::rename(&fresh, &dest)).map_err(|e| {
                    let _ = std::fs::remove_file(&fresh);
                    format!("couldn't write {rel}: {e}")
                })?;
            }
            Ok(())
        };
        if let Err(e) = put(&mut done) {
            // back to how it was
            for (dest, aside) in done.iter().rev() {
                let _ = std::fs::remove_file(dest);
                if let Some(a) = aside {
                    let _ = patiently(|| std::fs::rename(a, dest));
                }
            }
            return Err(e);
        }
        Ok(done.into_iter().filter_map(|d| d.1).collect())
    }

    /// The `.old` files an update left beside the program (Windows keeps them while the old program runs).
    pub fn tidy() {
        let Some(exe) = crate::softgl::installed() else { return };
        let mut left = vec![PathBuf::from(format!("{}.old", exe.display()))]; // the installer leaves this one
        left.extend(crate::store::load("update-old").unwrap_or_default().lines().map(PathBuf::from));
        for p in left.iter().filter(|p| p.extension().is_some_and(|e| e == "old") && p.with_extension("").exists()) {
            let _ = std::fs::remove_file(p);
        }
    }

    /// a package path without its top folder, or None for anything that could leave the folder
    fn inner(name: &str) -> Option<String> {
        let rel = name.split_once('/')?.1;
        (!rel.is_empty() && !rel.ends_with('/') && !rel.contains('\\') && !rel.contains(':') && rel.split('/').all(|c| !c.is_empty() && c != "." && c != "..")).then(|| rel.to_string())
    }

    /// The files of a zip (stored or deflated; our own release zips), top folder dropped.
    #[cfg_attr(target_os = "macos", allow(dead_code))]
    pub fn unzip(z: &[u8]) -> Result<Vec<(String, Vec<u8>)>, String> {
        use std::io::Read;
        let bad = || "not a zip this can read".to_string();
        let u16at = |i: usize| z.get(i..i + 2).map(|b| u16::from_le_bytes([b[0], b[1]]) as usize).ok_or_else(bad);
        let u32at = |i: usize| z.get(i..i + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize).ok_or_else(bad);
        let end = (0..=z.len().saturating_sub(22)).rev().take(70_000).find(|&i| z[i..i + 4] == [0x50, 0x4b, 5, 6]).ok_or_else(bad)?;
        let (count, mut at) = (u16at(end + 10)?, u32at(end + 16)?);
        let mut out = Vec::new();
        for _ in 0..count {
            if u32at(at)? != 0x0201_4b50 {
                return Err(bad());
            }
            let (method, csize, usize_, nlen, xlen, clen, local) = (u16at(at + 10)?, u32at(at + 20)?, u32at(at + 24)?, u16at(at + 28)?, u16at(at + 30)?, u16at(at + 32)?, u32at(at + 42)?);
            let name = std::str::from_utf8(z.get(at + 46..at + 46 + nlen).ok_or_else(bad)?).map_err(|_| bad())?;
            at += 46 + nlen + xlen + clen;
            let Some(rel) = inner(name) else { continue };
            if usize_ > 400 << 20 {
                return Err(bad());
            }
            let start = local + 30 + u16at(local + 26)? + u16at(local + 28)?;
            let raw = z.get(start..start + csize).ok_or_else(bad)?;
            let data = match method {
                0 => raw.to_vec(),
                8 => {
                    let mut v = Vec::with_capacity(usize_);
                    flate2::read::DeflateDecoder::new(raw).take(usize_ as u64 + 1).read_to_end(&mut v).map_err(|e| e.to_string())?;
                    v
                }
                _ => return Err(bad()),
            };
            if data.len() != usize_ {
                return Err(bad());
            }
            out.push((rel, data));
        }
        Ok(out)
    }

    /// The files of a .tar.gz, top folder dropped (through the system's tar, into a scratch folder).
    #[cfg(all(not(target_os = "macos"), not(windows)))]
    fn untar(file: &Path) -> Result<Vec<(String, Vec<u8>)>, String> {
        let tmp = std::env::temp_dir().join(format!("app-update-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).map_err(|e| e.to_string())?;
        let res = run("tar", &["-xzf".as_ref(), file.as_os_str(), "-C".as_ref(), tmp.as_os_str()]).and_then(|_| {
            let top = std::fs::read_dir(&tmp).map_err(|e| e.to_string())?.flatten().map(|e| e.path()).find(|p| p.is_dir()).ok_or("an empty package")?;
            let mut out = Vec::new();
            for f in std::fs::read_dir(&top).map_err(|e| e.to_string())?.flatten() {
                if f.path().is_file() {
                    out.push((f.file_name().to_string_lossy().to_string(), std::fs::read(f.path()).map_err(|e| e.to_string())?));
                }
            }
            Ok(out)
        });
        let _ = std::fs::remove_dir_all(&tmp);
        res
    }
    #[cfg(windows)]
    fn untar(_: &Path) -> Result<Vec<(String, Vec<u8>)>, String> {
        Err("not used on Windows".into())
    }

    #[cfg(test)]
    mod tests {
        use super::{patiently, swap_in};

        #[test]
        fn a_file_held_for_a_moment_is_waited_for_and_one_held_for_good_leaves_the_old_program() {
            let dir = std::env::temp_dir().join(format!("gcarve-swap-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            let at = |n: &str| dir.join(n);
            let read = |n: &str| std::fs::read_to_string(at(n)).unwrap_or_default();
            std::fs::write(at("a.dll"), "old a").unwrap();
            std::fs::write(at("app.exe"), "old").unwrap();
            let files = vec![("a.dll".to_string(), b"new a".to_vec()), ("app.exe".to_string(), b"new".to_vec())];
            // really held, the way a scanner does it: open without letting others rename
            #[cfg(windows)]
            {
                use std::os::windows::fs::OpenOptionsExt;
                let hold = || std::fs::OpenOptions::new().read(true).share_mode(1).open(at("app.exe")).unwrap();
                let h = hold();
                let e = swap_in(&dir, &files).unwrap_err();
                assert!(e.contains("app.exe") && read("app.exe") == "old" && read("a.dll") == "old a" && !at("app.exe.new").exists(), "{e}");
                drop(h);
                let h = hold();
                std::thread::spawn(move || {
                    std::thread::sleep(std::time::Duration::from_secs(2));
                    drop(h);
                });
            }
            assert_eq!(swap_in(&dir, &files).unwrap(), [at("a.dll.old"), at("app.exe.old")]);
            assert!(read("app.exe") == "new" && read("a.dll") == "new a" && read("app.exe.old") == "old");
            let _ = std::fs::remove_dir_all(&dir);
            // the waiting itself, on every system
            let mut n = 0;
            let mut busy = |code: i32, times: u32| {
                n = 0;
                let r = patiently(|| {
                    n += 1;
                    if n <= times { Err(std::io::Error::from_raw_os_error(code)) } else { Ok(()) }
                });
                (r.is_ok(), n)
            };
            assert_eq!((busy(32, 3), busy(5, 1), busy(2, 1)), ((true, 4), (true, 2), (false, 1)));
        }

        #[test]
        fn a_checksum_line_must_match_and_zip_paths_stay_inside() {
            // sha256("abc")
            let sums = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad  App-1.0-macOS.dmg\n00  other.zip\n";
            assert!(super::check_sum(b"abc", "App-1.0-macOS.dmg", sums).is_ok());
            assert!(super::check_sum(b"abd", "App-1.0-macOS.dmg", sums).is_err());
            assert!(super::check_sum(b"abc", "missing.zip", sums).is_err());
            assert_eq!(super::inner("App-1.0/software/a.dll").as_deref(), Some("software/a.dll"));
            for bad in ["App/../x", "App/", "top-only", "App/a\\b", "App/c:/x", "App//x"] {
                assert!(super::inner(bad).is_none(), "{bad}");
            }
            // a stored zip of one file in a top folder (local header, central directory, end record)
            let (name, data) = (b"App-1.0/app.exe", b"hello");
            let mut z = vec![0x50, 0x4b, 3, 4];
            z.extend([0u8; 14]);
            z.extend((data.len() as u32).to_le_bytes());
            z.extend((data.len() as u32).to_le_bytes());
            z.extend((name.len() as u16).to_le_bytes());
            z.extend([0u8; 2]);
            z.extend(name);
            z.extend(data);
            let cd = z.len();
            z.extend([0x50, 0x4b, 1, 2]);
            z.extend([0u8; 16]);
            z.extend((data.len() as u32).to_le_bytes());
            z.extend((data.len() as u32).to_le_bytes());
            z.extend((name.len() as u16).to_le_bytes());
            z.extend([0u8; 12]);
            z.extend(0u32.to_le_bytes());
            z.extend(name);
            let cd_len = z.len() - cd;
            z.extend([0x50, 0x4b, 5, 6, 0, 0, 0, 0, 1, 0, 1, 0]);
            z.extend((cd_len as u32).to_le_bytes());
            z.extend((cd as u32).to_le_bytes());
            z.extend([0u8; 2]);
            assert_eq!(super::unzip(&z).unwrap(), vec![("app.exe".to_string(), b"hello".to_vec())]);
        }
    }
}
