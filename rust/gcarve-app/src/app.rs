// "Is not this the carpenter, the son of Mary?" Mark 6:3 (KJV)

//! Window layout: menu bar, mode bar (Design / Simulate), tool rail (left), inspector (right), canvas.
//! Both side panels fold to a thin edge like the Qt app. Documents live in tabs (tabs.rs): the current one is in
//! the `canvas` / `name` / `cloud_id` / `project_path` / `gen` fields, the others wait in `tabs`.

#[allow(unused_imports)] // a file may only use it under one cfg
use gcarve_ui::i18n;
use crate::canvas::{Canvas, Request, Tool};
use crate::widgets::TipExt;
use crate::popups::Dialogs;
use crate::files::{self, Files, Loaded, Picked};
use crate::palette::{self, Palette};
use crate::tabs::{self, DocState, TabAct};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use crate::units;
use crate::cloud::{Cloud, Reply};
// ---- CAM dialogs / simulation (dialogs/*, playback, view3d, toollib, posts, jobs) ----
use crate::dialogs::{self, Dialogs as CamDialogs, Host};
use crate::playback::Player;
use crate::posts::UserPosts;
use crate::view3d::View3d;
use gcarve_core::pipeline::{self, Generated};
use gcarve_core::project;
use crate::inspector;
use crate::shell::{self, Mode, Shell};
use crate::theme;
use eframe::egui::{self, RichText};

/// safety findings + files waiting for "export anyway"
/// Export dialog state (Qt ExportGuard.qml)
struct ExportDlg {
    air: bool,
    /// the ticked toolpaths, and one file for each or not
    pick: pipeline::Pick,
    /// opened from this folder's Export button: the files are named after it
    group: Option<String>,
    /// air-cut raise text (project unit)
    raise: String,
    /// editable file names, one per output file
    names: Vec<String>,
    /// (tools, toolpaths) per file
    plan: Vec<(String, String)>,
    issues: Vec<String>,
    /// the drawing (`Canvas::rev`) the plan and the safety list were made from, and its toolpaths
    rev: u64,
    listed: Vec<gcarve_core::document::Op>,
    /// also write <project>_setup.html (the printable job sheet)
    sheet: bool,
    /// web: several files go into one .zip
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    zip: bool,
    /// cut a board longer than the machine in sections: on, along Y, tile length and overlap (project unit)
    tile: bool,
    tile_y: bool,
    /// a file longer than `split_h` hours is written in parts
    split: bool,
    split_h: String,
    tile_len: String,
    tile_overlap: String,
    /// also write a ghost run of every file: spindle off, bit raised above the board (remembered: store "export-ghost")
    ghost: bool,
    /// the G-code style the plan was made for: picking another one in the dialog replans the files
    post: String,
    #[cfg(not(target_arch = "wasm32"))]
    folder: Option<PathBuf>,
}

/// The export window's list: which toolpaths go into the files, and one file for each or not. True = changed.
fn export_ticks(ui: &mut egui::Ui, doc: &gcarve_core::document::Document, pick: &mut pipeline::Pick) -> bool {
    let before = pick.clone();
    ui.horizontal(|ui| {
        ui.label(RichText::new(i18n::t("Toolpaths to export")).size(11.0).font(crate::widgets::bold(11.0)).color(theme::text_dim()));
        for (label, on) in [(i18n::t("Tick all"), true), (i18n::t("Tick none"), false)] {
            if ui.small_button(label).clicked() {
                pick.keep.fill(on);
            }
        }
    });
    egui::ScrollArea::vertical().id_salt("export-ticks").max_height(132.0).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 2.0;
        for (on, op) in pick.keep.iter_mut().zip(&doc.ops) {
            let bit = usize::try_from(op.tool).ok().and_then(|t| doc.tools.get(t)).map_or("?", |t| t.name.as_str());
            let off = if op.visible { String::new() } else { format!("  ·  {}", i18n::t("switched off in the list")) };
            crate::widgets::checkbox(ui, on, format!("{}  ·  {bit}{off}", op.name));
        }
    });
    if crate::widgets::checkbox(ui, &mut pick.each, i18n::t("One file per toolpath")).tip(i18n::t("Also where two toolpaths in a row use the same bit. Off: a new file starts when the bit changes")).changed() {
        crate::store::save("export-each", if pick.each { "1" } else { "0" });
    }
    // (under the boxes: they must not move when it comes and goes)
    let out = pick.left_out(doc);
    if !out.is_empty() {
        let names = if out.len() > 6 { format!("{}, …", out[..6].join(", ")) } else { out.join(", ") };
        ui.add(egui::Label::new(RichText::new(i18n::tf("Not in the files ({n}): {names}", &[("n", &out.len()), ("names", &names)])).size(12.0).color(theme::warning())).wrap());
    }
    *pick != before
}

/// "4", "1.5", "0,5": the longest a file may take, in hours (at least six minutes: a typing slip made hundreds of files)
fn split_hours(text: &str) -> Option<f64> {
    gcarve_core::expr::typed_number(text).filter(|h| (0.1..=1000.0).contains(h))
}

/// what the safety check found, above "Export anyway" (Export dialog, Send to GCarve Control)
fn safety_list(ui: &mut egui::Ui, issues: &[String]) {
    ui.add(egui::Label::new(RichText::new(i18n::t("The safety check found problems in this job. Fix them, or export anyway if you are sure:")).color(theme::warning()).font(crate::widgets::bold(theme::FONT_SIZE))).wrap());
    for i in issues {
        ui.add(egui::Label::new(format!("• {}", i18n::msg(i))).wrap());
    }
}

/// seconds after the last edit before the previews are worked out again
const GEN_PAUSE: f64 = 0.4;
/// store key: the last folder G-code was exported to (desktop)
#[cfg(not(target_arch = "wasm32"))]
const EXPORT_FOLDER_KEY: &str = "export-folder";
/// fastest simulation playback (× machine time): above it each frame only stamps more moves
const MAX_SIM_SPEED: f64 = 200.0;

/// A cloud save on its way: which document it was, and its canvas.rev when sent
struct CloudSave {
    /// the cloud project it goes into ("" = a new one)
    id: String,
    name: String,
    doc: u64,
    rev: u64,
    /// Save was pressed again meanwhile: once more when this one is answered (it needs the new version number)
    again: bool,
}

/// a save the account refused, waiting for the person's answer
struct Refused {
    doc: u64,
    /// the version this drawing was made from
    base: i64,
    c: gcarve_ui::conflict::Conflict,
}

pub struct App {
    canvas: Canvas,
    /// AI assistants over MCP (Help › AI Assistants…, mcp.rs)
    mcp: crate::mcp::State,
    mode: Mode,
    left_open: bool,
    right_open: bool,
    status: String,
    message: String,   // last file/command result
    name: String,      // project name in the title
    files: Files,
    shell: Shell,      // mode-layout chrome state (inspector tab, selected toolpath, palette…)
    frame: u64,
    gen: Option<Generated>,
    gen_rev: u64,
    /// which toolpaths `gen` holds (by index); while drawing only the ones on screen are worked out
    gen_cov: Vec<bool>,
    /// the last edit seen (document rev, dialog settings) and when: previews wait `GEN_PAUSE` after it
    edit_seen: (u64, Option<(Option<usize>, gcarve_core::document::Op)>),
    edit_at: f64,
    /// View › Every Toolpath While Drawing (store `design-all-paths`): off = only the picked toolpath / the one in its dialog
    all_paths: bool,
    /// toolpath previews on at all (status bar Paths, ⇧⌘T, the Toolpaths tab's Show switch; store `show-paths`, per
    /// device): off = nothing is drawn or worked out while drawing. Copied onto the canvas each frame.
    show_paths: bool,
    /// account library sync: the account copy has been merged (uploads only after that), last uploaded library rev
    lib_ready: bool,
    lib_pushed: u64,
    /// the shared item whose "No thanks" waits for a yes (0 = none)
    share_no: i64,
    /// the status line's message and since when (egui seconds)
    message_seen: (String, f64),
    /// the shared item being fetched: taken off the account's list once it is here
    share_taking: i64,
    /// bits, machines: something may have to go up; an upload is on its way; how often in a row the account had a newer one
    lib_sync: [(bool, bool, u8); 2],
    /// the server counts the lists: nothing goes up any more without the number it was made from
    lib_counts: bool,
    /// asked for the account's lists once more, because nothing counted as agreed any more
    lib_asked: bool,
    /// Shared with me: waiting shares, window open
    shares: Vec<crate::cloud::ShareInfo>,
    shares_open: bool,
    /// File › Share Project…: the email row for sending the open project to someone
    share_project: Option<dialogs::share::ShareBox>,
    /// the open toolpath dialog's settings the previews were last built with (live preview)
    gen_draft: Option<(Option<usize>, gcarve_core::document::Op)>,
    export: Option<ExportDlg>,
    /// Send to GCarve Control waiting for "Export anyway": the files as they were checked
    send_ask: Option<pipeline::ExportResult>,
    // ---- CAM dialogs / simulation ----
    cam: CamDialogs,
    posts: UserPosts,
    /// toolpath template library (templates.rs)
    templates: crate::templates::Templates,
    player: Player,
    view3d: View3d,
    /// Design's 3D view of the models (inbox #236): its own camera, and a carving of only the models (key = what it
    /// was built from)
    model_view: View3d,
    model_player: Player,
    model_key: u64,
    /// the simulation is about to be rebuilt: this frame shows "Preparing the simulation" first
    sim_wait: bool,
    /// a toolpath folder's Export: only its toolpaths are exported (None = all)
    /// View › All Sheets: every sheet side by side (allsheets.rs), remembered per device
    all_sheets: bool,
    /// files picked / dropped, read one frame after the "Opening…" card is shown (`busy_card`)
    opening: Vec<Picked>,
    open_wait: bool,
    /// toolpaths of a big drawing are about to be rebuilt: this frame shows "Generating toolpaths" first
    /// toolpaths being worked out one per frame behind the progress card
    gen_step: Option<GenStep>,
    /// desktop: previews are worked out on a second thread while drawing, so an edit never waits for them
    gen_job: Option<GenJob>,
    /// that thread stopped without an answer once: work on this one from then on (its failure then shows as usual)
    gen_bg_off: bool,
    /// tests run frozen and work in the frame; this one switches the second thread on for them
    gen_bg_test: bool,
    /// a SpaceMouse allowed earlier was looked for
    puck_tried: bool,
    puck_filter: crate::spacemouse::Filter,
    puck_trace: crate::spacemouse::Trace,
    view_3d: bool,
    watch_pending: bool,
    /// simulation shown over the Design canvas (Qt canvas.showSim: Watch the Cut stays in Design); Simulate mode always shows it
    show_sim: bool,
    shot: bool,
    // web: recovery copy (recover.rs): pending prompt, when to write the next copy (ctx time), last dirty flag sent to the page
    recover: Option<crate::recover::Recovery>,
    no_copy_told: bool, // said once that no safety copy could be kept
    recover_at: Option<f64>,
    /// how long the last safety copy took to write (s), and the drawing's `rev` in it
    recover_took: f64,
    recover_kept: u64,
    recover_rev: u64,
    last_dirty: bool,
    /// a drawing is on screen (web: the page asks before a reload)
    last_open: bool,
    pending_dialog: String,
    project_path: Option<PathBuf>, // desktop: where the project is saved (always None on the web)
    #[cfg(not(target_arch = "wasm32"))]
    jobs: crate::jobs::Jobs,
    // ---- tabs, files, window ----
    doc_id: u64,                 // id of the current document (DocState::id)
    cloud_saving: Vec<CloudSave>, // the cloud saves in flight
    next_doc_id: u64,
    tabs: Vec<Option<DocState>>, // tab order; None = the current document (in the fields above)
    cur: usize,
    recent: Vec<String>,
    confirm: Option<Pending>,    // "Save changes to …?" before closing a dirty tab / quitting
    #[cfg(all(target_os = "macos", not(test)))]
    mac_menu: crate::macmenu::MacMenu, // the menus in the screen's menu bar
    after_save: Option<(u64, Pending)>, // continue once the Save As of that document lands
    palette: Palette,
    /// web: `?open=<project id>` in the address (GSketch's Send to GCarve): opened once the session is known
    open_at_start: Option<String>,
    /// /app/?share=1 (the "Share your project" button on gworkshop.app/projects): sign in, pick a project, then the
    /// Share to Community box (steps below, 0 = off)
    share_start: u8,
    title: String,               // last window title sent
    about_open: bool,
    /// usage counts: op count while the toolpath dialog was open; "toolpath" already sent this session
    ops_before: Option<usize>,
    counted_toolpath: bool,
    /// Quit was asked for (⌘Q, app menu): on macOS the window's close button only hides the app
    quitting: bool,
    /// drawings (as they were) Discard was pressed for in this quit
    quit_discard: Vec<(u64, u64)>,
    /// drawings whose save waits until the one of another tab with the same project is answered
    cloud_wait: Vec<u64>,
    quit_frame: u64,
    /// a quit asked for while something was still being saved: when it began (egui time); it goes on once the save lands
    quit_wait: Option<f64>,
    quit_force: bool, // that save never answered: stop waiting for it
    /// usage steps already sent this visit (`step`)
    steps: std::collections::BTreeSet<&'static str>,
    counted_open: bool,
    /// signed in as an admin: usage isn't counted
    staff: bool,
    /// web smoke test (`?smoke`): stage and the first stage's numbers
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    smoke_step: u8,
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    smoke_note: String,
    guide: dialogs::guide::Guide,
    ui_state: UiState,
    cloud: Cloud,
    cloud_rev: i64,            // …and the version of it (tabs.rs)
    refused: Vec<Refused>,
    reopen: Option<u64>,       // the drawing that the project being opened takes the place of ("Use that one")
    cloud_id: String,          // cloud project this document came from / was saved to
    account: gcarve_ui::account::Account,
    /// web start: the sign-in box only appears once the session check says nobody is signed in
    /// Help ▸ Request a Change
    help: gcarve_ui::help::Help,
    /// dev: GCARVE_MOVIE=dir writes the simulation as numbered PNG frames (see `movie_tick`)
    #[cfg_attr(not(all(feature = "screenshot", not(target_arch = "wasm32"))), allow(dead_code))] // read only by movie_tick
    movie: Option<(std::path::PathBuf, usize, usize, bool)>,
    projects: dialogs::projects::ProjectsDialog,
    dialogs: Dialogs,  // vector-op / text dialogs (popups.rs)
    select_all_on_load: bool, // dev hook GCARVE_SELECT=all
    /// why the account box opened (shown on top of it; cleared when it closes)
    /// last frame's canvas tool: picking Measure brings the Properties tab (its readout) forward
    prev_tool: Tool,
    dev_measure: bool,       // desktop: the account dialog can't be dismissed until licensed (Qt desktopGate)
    // account app defaults (Qt Main.qml prefsLoaded / prefsPush)
    prefs_seen: dialogs::prefs::Synced, // last synced settings handled (saved, pushed, applied to a blank tab)
    prefs_push_at: Option<f64>,         // push 1.5 s after the last edit
    prefs_from_server: bool,            // the change came from the account: don't push it back
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        theme::init();
        theme::apply(&cc.egui_ctx);
        gcarve_ui::i18n::init(); // before the fonts: Japanese / Chinese need the system CJK fallback
        crate::fonts::install(&cc.egui_ctx);
        gcarve_ui::fonts::fetch_cjk(&cc.egui_ctx);
        crate::icons::install(&cc.egui_ctx, crate::app_icons::RAW);
        let files = Files::default();
        #[cfg(target_os = "macos")]
        gcarve_ui::macopen::set_waker(&cc.egui_ctx);
        #[cfg(not(target_arch = "wasm32"))]
        for arg in std::env::args().skip(1).filter(|a| !a.starts_with("--") && !cfg!(test)) {
            files.open_path(std::path::Path::new(&arg)); // gcarve project.tlp / file.svg
        }
        #[cfg(not(target_arch = "wasm32"))]
        let dialog = std::env::var("GCARVE_DIALOG").unwrap_or_default();
        #[cfg(target_arch = "wasm32")]
        let dialog = String::new();
        #[cfg(not(target_arch = "wasm32"))]
        let mode = if std::env::var("GCARVE_MODE").as_deref() == Ok("simulate") { Mode::Simulate } else { Mode::Design }; // dev: screenshots ("toolpaths" = Design + Toolpaths tab)
        #[cfg(target_arch = "wasm32")]
        let mode = Mode::Design;
        let shot = std::env::var("GCARVE_SHOT").is_ok();
        let ui_state = if shot { UiState::default() } else { UiState::load() }; // screenshots use the stock layout (Qt: temp settings)
        let prefs = if shot { dialogs::prefs::Prefs { canvas_color: if theme::is_light() { 0xc8c8c8 } else { 0x262626 }, ..Default::default() } } else { dialogs::prefs::Prefs::load() }; // screenshots: stock settings (Qt: temp settings)
        gcarve_ui::help::init("gworkshopapps/gcarve", env!("CARGO_PKG_VERSION"));
        gcarve_ui::help::offer_crash_reports(); // "it stopped last time: tell us?" (crash.txt from the panic hooks)
        if !cfg!(test) {
            // (tests: one switch for the whole program, and every app a parallel test starts would flip it back)
            gcarve_ui::cloud::set_reports(crate::store::load("reports-off").as_deref() != Some("1")); // Preferences › Send problem reports
        }
        gcarve_ui::help::set_download_page("https://gcarve.app/download/");
        gcarve_ui::help::set_self_install(true); // Install update puts the new version in place of this one and restarts
        let mut app = App { quit_discard: Vec::new(), cloud_wait: Vec::new(), mcp: Default::default(), files, mode, canvas: new_canvas(&prefs), left_open: ui_state.tool_rail, right_open: ui_state.side_panel, status: String::new(), message: i18n::t("Open a VCarve project (.crv), an SVG, DXF or PDF, or draw with R / E / P.").into(), name: i18n::t("Untitled").into(), shell: Shell::new(), frame: 0, gen: None, gen_rev: 0, gen_cov: Vec::new(), edit_seen: (0, None), edit_at: 0.0, show_paths: shot || crate::store::load("show-paths").as_deref() != Some("0"), all_paths: std::env::var("GCARVE_ALL_PATHS").map_or(shot || crate::store::load("design-all-paths").as_deref() == Some("1"), |v| v == "1"), lib_ready: false, lib_pushed: 0, share_no: 0, message_seen: Default::default(), share_taking: 0, lib_sync: Default::default(), lib_counts: false, lib_asked: false, shares: Vec::new(), shares_open: false,
            share_project: None, gen_draft: None, export: None, send_ask: None, cloud: Cloud::new(), cloud_rev: 0, refused: Vec::new(), reopen: None, cloud_id: String::new(), account: Default::default(), help: Default::default(), movie: std::env::var("GCARVE_MOVIE").ok().map(|d| (d.into(), 0, std::env::var("GCARVE_MOVIE_FRAMES").ok().and_then(|n| n.parse().ok()).unwrap_or(600), false)), projects: Default::default(), dialogs: Dialogs::default(), select_all_on_load: false, prev_tool: Tool::Select, dev_measure: false,
            prefs_seen: prefs.synced.clone(), prefs_push_at: None, prefs_from_server: false,
            cam: CamDialogs { prefs, ..Default::default() }, posts: UserPosts::load(), templates: Default::default(), player: Player::default(), view3d: View3d::load(shot), model_view: View3d::load(true), model_player: Player::default(), model_key: 0, sim_wait: false, all_sheets: !shot && crate::store::load("all-sheets").as_deref() == Some("1") || std::env::var("GCARVE_ALL_SHEETS").is_ok(), opening: Vec::new(), open_wait: false, gen_step: None, gen_job: None, gen_bg_off: false, gen_bg_test: false, puck_tried: shot, puck_filter: Default::default(), puck_trace: Default::default(), view_3d: false, watch_pending: false, show_sim: false, shot, pending_dialog: String::new(), recover: if shot { None } else { claim_recover(); crate::recover::load() }, recover_at: None, recover_rev: 0, recover_took: 0.0, recover_kept: 0, last_dirty: false, last_open: false,
            project_path: None,
            #[cfg(not(target_arch = "wasm32"))]
            jobs: crate::jobs::Jobs::load(),
            doc_id: 1, cloud_saving: Vec::new(), no_copy_told: false, next_doc_id: 2, tabs: vec![None], cur: 0, recent: if cfg!(target_arch = "wasm32") { Vec::new() } else { files::recent() }, confirm: None, after_save: None, palette: Palette::default(), open_at_start: None, share_start: 0, title: String::new(), about_open: false, ops_before: None, counted_toolpath: false, quitting: false, quit_frame: 0, quit_wait: None, quit_force: false, steps: Default::default(), counted_open: false, staff: false, smoke_step: 0, smoke_note: String::new(), guide: Default::default(), ui_state,
            #[cfg(all(target_os = "macos", not(test)))]
            mac_menu: Default::default(),
        };
        // keyboard zoom is the canvas's (⌘+ / ⌘− / ⌘0), not the whole UI's
        cc.egui_ctx.options_mut(|o| o.zoom_with_keyboard = false);
        // ---- CAM dialogs / simulation ----
        app.cam.prefs.apply(&cc.egui_ctx, app.shot);
        app.canvas.hit_scale = app.cam.prefs.hit_scale();
        crate::icons::install(&cc.egui_ctx, crate::app_icons::RAW);
        app.view_3d = dialog == "sim3d";
        if dialog == "sim3d" {
            app.mode = Mode::Simulate;
        }
        if dialog == "watch" {
            app.show_sim = true; // Qt --dialog watch: playback over Design
            app.watch_pending = true;
        }
        app.pending_dialog = dialog.clone(); // opened on frame 2, once the command-line file is in
        app.player.speed = 10.0; // SimBar default
        #[cfg(not(target_arch = "wasm32"))]
        {
            if let Ok(p) = std::env::var("GCARVE_STL") {
                app.files.open_path(std::path::Path::new(&p)); // dev: a 3D model for the relief dialogs
            }
            if dialog == "jobs" && app.shot {
                app.jobs = crate::jobs::Jobs::sample(); // dev: like the Qt --dialog jobs sample job
            }
        }
        app.cloud.check_session(&cc.egui_ctx);
        app.cloud.fetch_config(&cc.egui_ctx);
        #[cfg(not(target_arch = "wasm32"))]
        if let Ok(slug) = std::env::var("GCARVE_COMMUNITY") {
            app.cloud.community_open(&cc.egui_ctx, &slug); // dev: what /app/?community=<slug> does on the web
        }
        #[cfg(target_arch = "wasm32")]
        {
            // "Open in GCarve" on a community project page: /app/?community=<slug>
            let slug = web_sys::window().and_then(|w| w.location().search().ok()).and_then(|q| {
                q.trim_start_matches('?').split('&').find_map(|kv| kv.strip_prefix("community=")).filter(|s| !s.is_empty() && s.len() < 100 && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')).map(str::to_string)
            });
            if let Some(s) = slug {
                app.cloud.community_open(&cc.egui_ctx, &s);
            }
            app.share_start = u8::from(web_sys::window().and_then(|w| w.location().search().ok()).is_some_and(|q| q.trim_start_matches('?').split('&').any(|kv| kv == "share=1")));
            app.open_at_start = web_sys::window().and_then(|w| w.location().search().ok()).and_then(|q| {
                q.trim_start_matches('?').split('&').find_map(|kv| kv.strip_prefix("open=")).filter(|id| !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')).map(str::to_string)
            });
        }
        // the web app is open to everyone: no sign-in box at start (it opens when someone brings a file in or uses the cloud)
        app.account.open = dialog == "account" || dialog == "account-create";
        app.account.startup = false;
        if dialog == "request" {
            app.help.open_report(&app.cloud, "suggestion");
        }
        app.account.gate = dialog == "licence"; // dev: the desktop licence gate in a screenshot
        app.guide.open = dialog == "guide"; // dev: Help ▸ How Do I…?
        app.mcp.open = dialog == "mcp"; // dev: Help › AI Assistants…
        app.dev_measure = dialog == "measure"; // dev: a finished measurement, set once the project has loaded
        app.account.open |= app.account.gate;
        app.projects.open = dialog == "cloud";
        if app.projects.open {
            // dev screenshot: a few sample projects in folders
            let p = |n: &str, f: &str| crate::cloud::ProjectInfo { id: n.into(), name: n.into(), folder: f.into(), size: 40_000, updated: 1_791_000_000, ..Default::default() };
            app.cloud.projects = vec![p(i18n::t("Welcome sign"), ""), p(i18n::t("Cabinet doors"), i18n::t("Kitchen")), p(i18n::t("Drawer fronts"), i18n::t("Kitchen")), p(i18n::t("Bar top"), i18n::t("Shop/Signs")), p(i18n::t("Logo"), i18n::t("Shop"))];
            app.cloud.storage = Some((13_400_000, 41_943_040, 5, 200));
        }
        app.shell.side_tab = if app.mode == Mode::Design { 0 } else { 2 }; // Qt setMode
        #[cfg(not(target_arch = "wasm32"))]
        if std::env::var("GCARVE_MODE").as_deref() == Ok("toolpaths") {
            app.shell.side_tab = 2;
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            if let Some(t) = std::env::var("GCARVE_TAB").ok().and_then(|t| t.parse().ok()) { app.shell.side_tab = t } // dev: screenshots
            app.shell.op_sel = std::env::var("GCARVE_TPSEL").ok().and_then(|t| t.parse().ok()); // dev: a picked toolpath
            if let Some(g) = std::env::var("GCARVE_TPGROUP").ok().and_then(|t| t.parse().ok()) { app.shell.tp_group = g }
            if dialog == "folded" { app.left_open = false; app.right_open = false }
            if dialog == "demo" { app.shell.push("demo") } // dev: the built-in demo as a first visitor gets it
            if let Ok(c) = std::env::var("GCARVE_COMMAND") { app.shell.push(&c) } // dev: run any menu command at start (screenshots of its dialog)
            // dev hooks for screenshots: GCARVE_TOOL=nodes|rect|…, GCARVE_SELECT=all, GCARVE_DIALOG=text|offset|dogbone|array|align|nest
            if let Ok(t) = std::env::var("GCARVE_TOOL") {
                if let Some((tool, _, _)) = Tool::ALL.iter().find(|(_, l, _)| l.eq_ignore_ascii_case(&t)) {
                    app.canvas.tool = *tool;
                }
            }
            let req = match dialog.as_str() { "text" => Some(Request::Text(false)), "offset" => Some(Request::Offset), "dogbone" => Some(Request::Dogbone), "array" => Some(Request::Array), "align" => Some(Request::Align), "nest" => Some(Request::Nest), "selector" => Some(Request::Selector), "vtexture" => Some(Request::Texture), "plates" => Some(Request::Plates), "shelfpins" => Some(Request::Pins), "rotarylayout" => Some(Request::RotaryLayout), "boxmaker" => Some(Request::BoxMaker), "puzzle" => Some(Request::Puzzle), "inlay" => Some(Request::Inlay), "hinge" => Some(Request::Hinge), "joinery" => Some(Request::Joinery), "stencil" => Some(Request::Stencil), "suggest" => Some(Request::Suggest), "qr" => Some(Request::Qr), _ => None };
            app.canvas.requests.extend(req);
            if dialog == "shapemenu" || dialog == "sizepopup" {
                app.canvas.shot_hook = dialog.clone();
            }
            if dialog == "palette" {
                app.palette.show();
                app.palette.query = "v".into();
            }
            app.select_all_on_load = std::env::var("GCARVE_SELECT").is_ok_and(|v| v == "all");
        }
        app
    }
}


/// A fresh document gets the user's saved bit library (Qt: new projects load tools.json) and the new-document
/// defaults (Preferences ▸ New documents).
fn new_canvas(prefs: &dialogs::prefs::Prefs) -> Canvas {
    let mut c = Canvas::default();
    c.doc.tools = crate::toollib::load();
    prefs.synced.new_doc.apply(&mut c);
    c.doc.material.rate = dialogs::job::last_rate();
    c.doc.sync_sheet();
    c.rev = 1;
    c
}

/// Window layout remembered between runs (Qt Settings category "ui").
#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
struct UiState {
    side_panel: bool,
    tool_rail: bool,
}

impl Default for UiState {
    fn default() -> Self {
        UiState { side_panel: true, tool_rail: true }
    }
}

impl UiState {
    fn load() -> Self {
        crate::store::load("ui.json").and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
    }
}

/// What waits for the "Save changes?" answer.
#[derive(Clone, Copy)]
enum Pending {
    CloseTab(u64),
    Quit,
}

// ---- account-synced settings (snap, grid, new-document defaults) ----
impl App {
    /// Every frame: the current canvas takes the snap / grid settings; a change is saved, pushed to the account
    /// 1.5 s after the last edit (Qt prefsPush), and an empty untouched tab takes new board defaults at once.
    fn sync_prefs(&mut self, ctx: &egui::Context) {
        shell::set_paying(self.cloud.paying());
        if theme::follow_system(ctx) {
            self.cam.prefs.apply(ctx, self.shot);
        }
        let s = &self.cam.prefs.synced;
        self.canvas.snap_prefs = s.snap;
        self.canvas.grid = s.grid;
        let now = ctx.input(|i| i.time);
        if *s != self.prefs_seen {
            if s.new_doc != self.prefs_seen.new_doc && DocState::blank(&self.canvas) && self.project_path.is_none() && self.cloud_id.is_empty() && !self.canvas.doc.can_undo() {
                s.new_doc.apply(&mut self.canvas);
            }
            if !std::mem::take(&mut self.prefs_from_server) && self.cloud.signed_in() {
                self.prefs_push_at = Some(now + 1.5);
            }
            self.prefs_seen = s.clone();
            if !self.shot {
                self.cam.prefs.save();
            }
        }
        if let Some(at) = self.prefs_push_at {
            if now >= at {
                self.prefs_push_at = None;
                self.cloud.push_prefs(ctx, serde_json::to_value(&self.cam.prefs.synced).unwrap_or_default());
            } else {
                ctx.request_repaint_after(std::time::Duration::from_secs_f64(at - now));
            }
        }
    }
}

// ---- documents in tabs ----
impl App {
    fn take_doc(&mut self) -> DocState {
        self.close_windows();
        DocState {
            id: self.doc_id,
            canvas: std::mem::take(&mut self.canvas),
            name: std::mem::take(&mut self.name),
            cloud_id: std::mem::take(&mut self.cloud_id),
            cloud_rev: std::mem::take(&mut self.cloud_rev),
            path: self.project_path.take(),
            gen: self.gen.take(),
            gen_rev: self.gen_rev,
            gen_cov: std::mem::take(&mut self.gen_cov),
        }
    }

    /// The windows about the open drawing go with it (⌘W with Export or Job Setup up wrote one drawing's board or
    /// files over another's).
    fn close_windows(&mut self) {
        if self.cam.close_for(&mut self.canvas.doc) {
            self.canvas.touch();
        }
        self.export = None;
        self.send_ask = None;
        self.share_project = None;
        self.dialogs.text.open = false;
    }

    fn put_doc(&mut self, mut d: DocState) {
        d.canvas.hit_scale = self.cam.prefs.hit_scale();
        self.doc_id = d.id;
        self.canvas = d.canvas;
        self.name = d.name;
        self.cloud_id = d.cloud_id;
        self.cloud_rev = d.cloud_rev;
        self.project_path = d.path;
        self.gen = d.gen;
        self.gen_rev = d.gen_rev;
        self.gen_job = None; // the other drawing's answer is not this one's
        self.gen_step = None;
        self.gen_cov = d.gen_cov;
        // per-document chrome
        self.shell.op_sel = None;
        self.shell.edit_for = None;
        // an open toolpath form belongs to the drawing it was opened on: its toolpath number means nothing in another
        // (error log 2026-11-30: editing toolpath 7, then New Tray opened a new tab, OK panicked on an empty list)
        self.cam.op = None;
        self.gen_draft = None;
        let (speed, backlit) = (self.player.speed, self.player.backlit);
        self.player = Player::default();
        self.player.speed = speed;
        self.player.backlit = backlit;
    }

    fn switch_tab(&mut self, i: usize) {
        if i == self.cur || i >= self.tabs.len() {
            return;
        }
        let d = self.take_doc();
        self.tabs[self.cur] = Some(d);
        self.cur = i;
        let next = self.tabs[i].take().expect("tab");
        self.put_doc(next);
    }

    fn new_tab(&mut self) {
        let d = self.take_doc();
        self.tabs[self.cur] = Some(d);
        self.tabs.push(None);
        self.cur = self.tabs.len() - 1;
        let id = self.next_doc_id;
        self.next_doc_id += 1;
        self.put_doc(DocState::new(id, new_canvas(&self.cam.prefs)));
        self.gen_rev = self.canvas.rev.wrapping_sub(1); // generate on the next frame
    }

    /// Open-into: the current tab when it is empty and untouched, else a new one (Qt openInTab).
    fn open_target(&mut self) {
        // an empty drawing that is a saved file or an account project is not free either: the next thing opened
        // kept its path, and Save wrote the new drawing over that file
        // (nor is one whose first save is on its way: the answer's id and name went to what was opened in its place)
        let going_up = self.cloud.busy > 0 && self.cloud_saving.iter().any(|s| s.doc == self.doc_id);
        if !DocState::blank(&self.canvas) || self.project_path.is_some() || !self.cloud_id.is_empty() || going_up {
            self.new_tab();
        }
    }

    fn tab_index(&self, doc: u64) -> Option<usize> {
        if doc == self.doc_id {
            return Some(self.cur);
        }
        self.tabs.iter().position(|t| t.as_ref().is_some_and(|d| d.id == doc))
    }

    /// Close a tab, asking first when it has unsaved changes (Qt closeTab).
    fn close_tab(&mut self, i: usize) {
        if i >= self.tabs.len() {
            return;
        }
        self.switch_tab(i);
        if self.canvas.dirty {
            self.confirm = Some(Pending::CloseTab(self.doc_id));
        } else {
            self.drop_current_tab();
        }
    }

    fn drop_current_tab(&mut self) {
        self.close_windows();
        if self.tabs.len() == 1 {
            // a number of its own: the answer to a save still on its way is for the drawing that was here
            let id = self.next_doc_id;
            self.next_doc_id += 1;
            self.put_doc(DocState::new(id, new_canvas(&self.cam.prefs))); // the last tab becomes a fresh document
            self.gen_rev = self.canvas.rev.wrapping_sub(1);
            return;
        }
        self.tabs.remove(self.cur);
        self.cur = self.cur.min(self.tabs.len() - 1);
        let next = self.tabs[self.cur].take().expect("tab");
        self.put_doc(next);
    }

    /// The answer to "Save changes?" for the current document: `save` = save first (Save As when it has no path).
    fn resolve(&mut self, p: Pending, ctx: &egui::Context, save: bool) {
        if let Pending::CloseTab(id) = p {
            // the question was about this one, whatever opened since
            let Some(i) = self.tab_index(id) else { return };
            self.switch_tab(i);
        }
        if save && !self.save(ctx) {
            self.after_save = Some((self.doc_id, p)); // continues when the Save As lands
            return;
        }
        match p {
            Pending::CloseTab(id) => {
                if let Some(i) = self.tab_index(id) {
                    self.switch_tab(i);
                    self.drop_current_tab();
                }
            }
            Pending::Quit => {
                self.quit_frame = self.frame; // still quitting: the Close below lands next frame
                // still unsaved, only not asked about again: the quit may yet be cancelled at another drawing
                self.quit_discard.push((self.doc_id, self.canvas.rev));
                ctx.send_viewport_cmd(egui::ViewportCommand::Close); // asks again for the next dirty tab
            }
        }
    }

    /// File ▸ Save: to the project's file (desktop), else Save As; the cloud on the web. true = saved now.
    fn save(&mut self, ctx: &egui::Context) -> bool {
        if Cloud::web() {
            self.save_to_cloud(ctx);
            return false;
        }
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(p) = self.project_path.clone() {
            match gcarve_ui::store::write_file(&p, &files::project_file(&self.canvas.doc)) {
                Ok(()) => {
                    self.canvas.dirty = false;
                    self.recent = files::add_recent(&p);
                    self.message = crate::i18n::tf("Saved {name}", &[("name", &p.display())]);
                    return true;
                }
                Err(e) => {
                    self.message = i18n::tf("Cannot save {p}: {e}", &[("p", &(p.display())), ("e", &e)]);
                    self.cloud.report("save", &files::scrub(&format!("Cannot save {}: {e}", p.display()), &p.display().to_string()));
                }
            }
        }
        self.save_as();
        false
    }

    fn save_as(&mut self) {
        let bytes = files::project_file(&self.canvas.doc);
        #[cfg(not(target_arch = "wasm32"))]
        self.files.save_project_as(self.doc_id, self.canvas.rev, &self.name, bytes);
        #[cfg(target_arch = "wasm32")]
        files::save(&format!("{}.tlp", self.name), bytes, self.files.msg_tx.clone()); // browser download
    }

    /// The document is about to live in the file `to`. Another file than before is a copy: it leaves the account project of
    /// the one it was made from, or the next Save to Cloud would write over that. (The first file of a drawing from the
    /// account, under its own name, is still the same project.)
    fn moves_to(&mut self, doc: u64, to: &std::path::Path) {
        let (was, name, id, rev) = if doc == self.doc_id {
            (&self.project_path, &self.name, &mut self.cloud_id, &mut self.cloud_rev)
        } else {
            let Some(d) = self.tabs.iter_mut().flatten().find(|d| d.id == doc) else { return };
            (&d.path, &d.name, &mut d.cloud_id, &mut d.cloud_rev)
        };
        let same = match was {
            Some(p) => p == to,
            None => to.file_stem().is_some_and(|s| s.to_string_lossy() == name.as_str()),
        };
        if same {
            return;
        }
        id.clear();
        *rev = 0;
        self.refused.retain(|r| r.doc != doc);
        self.cloud_wait.retain(|d| *d != doc);
        self.cloud_saving.iter_mut().filter(|s| s.doc == doc).for_each(|s| s.doc = 0); // its answer is no longer about this one
    }

    /// A Save As was answered: that document now lives at `path` (as it was at `rev`), or None: nothing was saved.
    fn saved_as(&mut self, doc: u64, rev: u64, path: Option<PathBuf>, ctx: &egui::Context) {
        let waiting = self.after_save.take_if(|(d, _)| *d == doc);
        let Some(path) = path else { return }; // cancelled: what waited for it (closing the tab, quitting) is off too
        self.moves_to(doc, &path);
        let name = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.recent = files::add_recent(&path);
        }
        self.message = crate::i18n::tf("Saved {name}", &[("name", &path.display())]);
        match self.tab_index(doc) {
            Some(i) if i == self.cur => {
                self.canvas.dirty &= self.canvas.rev != rev; // edits made while the dialog was open stay unsaved
                self.name = name;
                self.project_path = Some(path);
            }
            Some(i) => {
                let d = self.tabs[i].as_mut().unwrap();
                d.canvas.dirty &= d.canvas.rev != rev;
                d.name = name;
                d.path = Some(path);
            }
            None => {}
        }
        if let Some((_, p)) = waiting {
            if let Some(i) = self.tab_index(doc) {
                self.switch_tab(i);
                if self.canvas.dirty {
                    self.confirm = Some(p); // changed since: ask again
                } else {
                    self.resolve(p, ctx, false);
                }
            }
        }
    }

    /// A picked / dropped / recent file: .tlp opens (in a tab), .svg / .dxf open or import, .stl / .3mf / .obj join the current one.
    /// One usage step per visit (web only, never for staff): the admin page shows how far first visits get.
    fn step(&mut self, name: &'static str) {
        if !self.staff && self.steps.insert(name) {
            self.cloud.event(name);
        }
    }

    fn open_picked(&mut self, f: Picked) {
        if f.name != i18n::t("GCarve demo.tlp") {
            self.step("import"); // a file of their own (the demo counts as "demo")
        }
        let Picked { name, bytes, path, import } = f;
        if crate::files::MODEL_EXTS.iter().any(|e| name.to_ascii_lowercase().ends_with(&format!(".{e}"))) {
            self.import_stl(&name, &bytes);
            return;
        }
        if !import {
            if let Some(i) = path.as_ref().and_then(|p| self.tab_with_path(p)) {
                self.switch_tab(i); // already open: switch instead of opening it twice
                return;
            }
            self.open_target();
        }
        match files::load(&mut self.canvas.doc, &name, &bytes) {
            Loaded::Project(..) if import => {
                // Import adds to the open drawing; a whole project would take its place, unsaved work and all
                self.message = i18n::tf("{name} is a whole project. Open it with File › Open.", &[("name", &name)]);
            }
            Loaded::Project(mut d, note) => {
                dialogs::relief::rehydrate(&mut d);
                let (tool, requests, hook) = (self.canvas.tool, std::mem::take(&mut self.canvas.requests), std::mem::take(&mut self.canvas.shot_hook)); // dev hooks set before the load
                self.canvas = Canvas::with_doc(*d);
                self.canvas.shot_hook = hook;
                self.canvas.hit_scale = self.cam.prefs.hit_scale();
                self.canvas.tool = tool;
                self.canvas.requests = requests;
                self.canvas.apply_bindings(); // saved values may come from another sheet's board (Qt load)
                self.canvas.mutated();
                self.canvas.dirty = false;
                self.gen_rev = self.canvas.rev.wrapping_sub(1);
                let tlp = note.is_empty();
                self.name = name.trim_end_matches(".tlpt").trim_end_matches(".tlp").trim_end_matches(".crv").trim_end_matches(".c2d").to_string();
                self.cloud_id.clear();
                self.cloud_rev = 0;
                self.message = if tlp { i18n::tf("Opened {name}: {shapes} shapes, {ops} toolpaths", &[("name", &name), ("shapes", &(self.canvas.doc.shapes.len())), ("ops", &(self.canvas.doc.ops.len()))]) } else { format!("Opened {name}: {note}") };
                if !tlp {
                    self.canvas.dirty = true; // never saved over the VCarve file: Save asks where the .tlp goes
                }
                self.offer_make_it();
                if let Some(p) = path.filter(|_| tlp) {
                    #[cfg(not(target_arch = "wasm32"))]
                    {
                        self.recent = files::add_recent(&p);
                    }
                    self.project_path = Some(p);
                }
                if self.select_all_on_load {
                    self.canvas.select_all();
                }
                #[cfg(not(target_arch = "wasm32"))]
                if std::env::var("GCARVE_SELECT").is_ok_and(|v| v == "text") {
                    // dev hook: the first text's glyphs (inspector text row)
                    let t = self.canvas.doc.texts.first().map_or(-1, |t| t.id);
                    self.canvas.sel = self.canvas.doc.shapes.iter().filter(|s| s.text == t).map(|s| s.id).collect();
                    self.canvas.sel_changed();
                }
                #[cfg(not(target_arch = "wasm32"))]
                if let Some(id) = std::env::var("GCARVE_SELECT").ok().and_then(|v| v.parse::<i32>().ok()) {
                    // dev hook: one shape by id (Qt --run canvas.selectIds([id]))
                    self.canvas.sel = [id].into_iter().collect();
                    self.canvas.sel_changed();
                }
            }
            Loaded::Imported(n, note) => {
                if self.name == i18n::t("Untitled") {
                    self.name = name.rsplit_once('.').map(|(a, _)| a.to_string()).unwrap_or(name.clone());
                }
                self.canvas.mutated();
                self.canvas.view = None;
                self.message = i18n::tf("{name}: {n} shapes. {note}", &[("name", &name), ("n", &n), ("note", &note)]);
                if note.starts_with("cut list") {
                    // the new parts and their labels: nested onto this board and as many more sheets as they need
                    let cut = self.canvas.doc.layers.iter().position(|l| l.name == i18n::t("Cut list") || l.name == i18n::t("Part labels"));
                    let off_board = self.canvas.doc.material.h + 1.0;
                    self.canvas.sel = self.canvas.doc.shapes.iter().filter(|s| cut.is_some() && gcarve_core::geom::bounds(&s.c).y0 > off_board && s.sheet == self.canvas.doc.active_sheet).map(|s| s.id).collect();
                    let placed = self.canvas.nest_selection_sheets(0.25, 0.5, 90, 0);
                    self.message = format!("{name}: {note}, nested on {} sheet(s) ({placed} placed). Apply a toolpath template to the \"Cut list\" layer to cut them all.", self.canvas.doc.sheets.len().max(1));
                }
            }
            Loaded::Image => match dialogs::trace::TraceDialog::new(&name, &bytes, &self.canvas.doc) {
                Ok(d) => self.cam.trace = Some(d),
                Err(e) => {
                    self.cloud.report("trace", &files::scrub(&e, &name));
                    self.message = e;
                }
            },
            Loaded::Model => self.import_stl(&name, &bytes),
            Loaded::Font(f) => self.message = crate::text::font_added(&f),
            Loaded::Gcode(text) => {
                if self.name == i18n::t("Untitled") {
                    self.name = name.rsplit_once('.').map(|(a, _)| a.to_string()).unwrap_or(name.clone());
                }
                self.cam.gimport = Some(dialogs::gimport::GcodeImportDialog::new(&name, text, &self.canvas.doc));
            }
            Loaded::Error(e) => {
                if !e.starts_with(files::NO_ARCHIVES) {
                    self.cloud.report("open", &files::scrub(&e, &name));
                }
                self.message = e;
            }
        }
    }

    fn tab_with_path(&self, p: &std::path::Path) -> Option<usize> {
        if self.project_path.as_deref() == Some(p) {
            return Some(self.cur);
        }
        self.tabs.iter().position(|t| t.as_ref().is_some_and(|d| d.path.as_deref() == Some(p)))
    }

    /// (label, dirty) per tab for the strip
    fn tab_labels(&self) -> Vec<(String, bool)> {
        self.tabs.iter().map(|t| match t {
            Some(d) => (d.name.clone(), d.canvas.dirty),
            None => (self.name.clone(), self.canvas.dirty),
        }).collect()
    }
}

/// rail id of the current canvas tool (Main.qml railCurrent)
fn tool_id(t: Tool) -> &'static str {
    match t {
        Tool::Select => "tool:select",
        Tool::Nodes => "tool:nodes",
        Tool::Rect => "tool:rect",
        Tool::Ellipse => "tool:ellipse",
        Tool::Polygon => "tool:polygon",
        Tool::Star => "tool:star",
        Tool::Polyline => "tool:polyline",
        Tool::Pen => "tool:curve",
        Tool::Arc => "tool:arc",
        Tool::Freehand => "tool:freehand",
        Tool::Measure => "tool:measure",
        Tool::Dimension => "tool:dimension",
        Tool::Angle => "tool:angle",
        Tool::Text => "tool:text",
        Tool::Corner => "tool:corner",
    }
}

impl App {
    /// A project saved with another machine, post or bits than this computer uses: offer to switch it (Make It).
    fn offer_make_it(&mut self) {
        if self.shot || self.canvas.doc.ops.is_empty() {
            return;
        }
        let reasons = dialogs::community::differences_here(&self.canvas.doc);
        if !reasons.is_empty() {
            self.cam.make_it = Some(dialogs::community::MakeIt::new(&self.canvas.doc, &self.name).with_reasons(reasons));
        }
    }

    fn simulating(&self) -> bool {
        self.mode == Mode::Simulate || self.show_sim
    }

    /// Which toolpaths need working out now (by index; a new one in its dialog is the last), and whether it can't
    /// wait for the edits to pause: simulating and exporting need every toolpath at once; drawing needs only the
    /// picked toolpaths and the one being set up, or all of them with View › Every Toolpath While Drawing.
    fn paths_wanted(&self, draft: Option<&(Option<usize>, gcarve_core::document::Op)>, n: usize) -> (Vec<bool>, bool) {
        let urgent = self.simulating() || self.export.is_some() || self.movie.is_some() || matches!(self.pending_dialog.as_str(), "export" | "aircut" | "setupsheet");
        if urgent || (self.canvas.show_paths && self.all_paths) {
            return (vec![true; n], urgent);
        }
        let mut w = vec![false; n];
        if self.canvas.show_paths {
            for i in self.shell.op_sel.into_iter().chain(self.shell.op_multi.iter().copied()).chain(draft.map(|d| d.0.unwrap_or(n.saturating_sub(1)))) {
                if let Some(x) = w.get_mut(i) {
                    *x = true;
                }
            }
        }
        (w, false)
    }

    /// Every toolpath of the document as it is now (export, setup sheet, Send to Control), worked out here if the
    /// previews held only some of them.
    /// What File › Export Vectors and Send to GBurn take: the selection, or every visible vector of this sheet, with
    /// its layer name
    fn export_items(&self) -> Vec<(&gcarve_core::geom::Contour, &str)> {
        let (doc, picked) = (&self.canvas.doc, &self.canvas.sel);
        doc.shapes
            .iter()
            .filter(|s| doc.shape_visible(s) && (picked.is_empty() || picked.contains(&s.id)))
            .map(|s| (&s.c, doc.layers.get(s.layer as usize).map_or("", |l| l.name.as_str())))
            .collect()
    }

    /// tests: every toolpath wanted while drawing, worked out on the second thread
    #[cfg(test)]
    pub fn test_bg_gen(&mut self) {
        self.gen_bg_test = true;
        self.all_paths = true;
        self.show_paths = true;
        self.canvas.rev += 1; // as after an edit
    }
    /// tests: None while the previews are behind the drawing, else whether they equal a fresh full run
    #[cfg(test)]
    pub fn test_gen_matches(&self) -> Option<bool> {
        let g = self.gen.as_ref().filter(|_| self.gen_rev == self.canvas.rev && self.gen_cov.iter().all(|c| *c))?;
        Some(g.paths == pipeline::regenerate(&self.canvas.doc).paths)
    }

    fn full_gen(&mut self) {
        let n = self.canvas.doc.ops.len();
        self.gen_step = None; // its card would stay up: nothing is left to work out
        if self.gen_rev == self.canvas.rev && self.gen_draft.is_none() && self.gen.is_some() && self.gen_cov.len() == n && self.gen_cov.iter().all(|c| *c) {
            return;
        }
        self.gen = Some(pipeline::regenerate(&self.canvas.doc));
        self.gen_cov = vec![true; n];
        self.gen_rev = self.canvas.rev;
        self.gen_draft = None; // an open dialog's preview is built again next frame
        self.canvas.gen_seq += 1;
    }

    fn set_mode(&mut self, m: Mode) {
        // the playback bar sits over the bottom of the canvas in Simulate: slide the view up by half its height
        // (same zoom) so a fitted board clears it, and back down again on the way out
        if (m == Mode::Simulate) != (self.mode == Mode::Simulate) {
            if let Some(v) = self.canvas.view.as_mut() {
                v.origin.y += if m == Mode::Simulate { -28.0 } else { 28.0 };
            }
        }
        if m == Mode::Simulate && !self.shell.tour.simulated {
            self.shell.tour.simulated = true;
            self.shell.tour.save();
        }
        self.mode = m;
        self.show_sim = false;
        match m {
            Mode::Design => self.shell.side_tab = 0,
            _ => {
                self.shell.side_tab = 2;
                self.canvas.set_tool(Tool::Select);
            }
        }
    }

    /// SpaceMouse, every frame: the 3D view orbits; the drawing pans with a slide and zooms with a lift / press.
    /// A device allowed earlier is looked for once at start.
    /// Design's 3D view (inbox #236): the board with the 3D models as they will be carved (combined, cut free or not),
    /// before any toolpath. Rebuilt when a model or the board changes.
    fn models_3d(&mut self, ui: &mut egui::Ui) {
        use std::hash::{Hash, Hasher};
        let doc = &self.canvas.doc;
        let m = &doc.material;
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (m.w.to_bits(), m.h.to_bits(), m.t.to_bits()).hash(&mut h);
        for r in &doc.reliefs {
            (r.id, r.x.to_bits(), r.y.to_bits(), r.w.to_bits(), r.h.to_bits(), r.depth.to_bits(), r.nx, r.ny).hash(&mut h);
            (r.free, r.combine, r.lift.to_bits(), r.mirror, r.height.len()).hash(&mut h);
            r.height.iter().step_by(61).for_each(|v| v.to_bits().hash(&mut h));
        }
        let key = h.finish();
        if key != self.model_key {
            self.model_key = key;
            let mut p = Player::default();
            if let Some(model) = gcarve_core::relief::composite(&doc.reliefs.iter().collect::<Vec<_>>()) {
                // the whole board, sampled no finer than the model (≤ 1 M cells)
                let res = (model.w / model.nx.max(1) as f64).max((m.w * m.h / 1.0e6).sqrt()).max(0.002);
                let (nx, ny) = ((m.w / res).ceil().max(1.0) as i32, (m.h / res).ceil().max(1.0) as i32);
                let depth = (0..nx * ny).map(|i| (-model.surface_at(((i % nx) as f64 + 0.5) * res, ((i / nx) as f64 + 0.5) * res)) as f32).collect();
                p.hf = gcarve_core::sim::HeightField { nx, ny, res, x0: 0.0, y0: 0.0, depth };
            }
            p.material = m.clone();
            // ready() wants one move; a zero-length rapid at the board corner draws nothing
            p.segs = vec![Default::default()];
            p.frame = key;
            self.model_view.show.paths = crate::view3d::ShowPaths::Hidden;
            self.model_view.show.cutter = false;
            self.model_view.show.rapids = false;
            self.model_player = p;
        }
        theme::over_canvas(|| self.model_view.ui(ui, &self.model_player, false));
        self.status = i18n::t("Drag to turn, scroll to zoom").to_string(); // fits the 230 px slot
    }

    fn puck(&mut self, ctx: &egui::Context, in_3d: bool) {
        if !self.puck_tried {
            self.puck_tried = true;
            crate::spacemouse::connect(false);
        }
        let Some(raw) = crate::spacemouse::axes() else {
            return;
        };
        let (dt, now) = ctx.input(|i| (i.stable_dt.min(0.1), i.time));
        if raw.iter().any(|v| v.abs() > 0.02) {
            self.puck_trace.push(now, raw);
        }
        if std::mem::take(&mut self.view3d.want_trace) {
            if self.puck_trace.is_empty() {
                self.message = i18n::t("No SpaceMouse movement recorded yet: move the puck, then save the trace").into();
            } else {
                files::save("gcarve-spacemouse-trace.csv", self.puck_trace.csv().into_bytes(), self.files.msg_tx.clone());
            }
        }
        let Some(a) = self.puck_filter.step(raw, dt) else {
            ctx.request_repaint_after(std::time::Duration::from_millis(50)); // the device doesn't wake the app
            return;
        };
        if in_3d {
            self.view3d.puck(a, dt, self.shell.canvas_rect.center());
        } else {
            if let Some(v) = self.canvas.view.as_mut() {
                v.origin += egui::vec2(a[0], a[1]) * 700.0 * dt;
            }
            self.zoom_by((-a[2] * dt * 1.6).exp());
        }
        ctx.request_repaint();
    }

    fn zoom_by(&mut self, k: f32) {
        let c = self.shell.canvas_rect.center();
        if let Some(v) = self.canvas.view.as_mut() {
            let k = (v.zoom * k).clamp(0.5, 5000.0) / v.zoom;
            v.origin = c + (v.origin - c) * k;
            v.zoom *= k;
        }
    }

    /// Shell command ids (Main.qml tbRun / railActivate). Unknown ids report "not available yet" in the status bar.
    fn run(&mut self, ctx: &egui::Context, id: &str) {
        note_command(id);
        let (head, arg) = id.split_once(':').unwrap_or((id, ""));
        match (head, arg) {
            ("new", _) => self.new_tab(),
            ("closetab", _) => self.close_tab(self.cur),
            ("open", _) if Cloud::web() && self.cloud.signed_in() => {
                self.projects.show(&self.name.clone());
                self.cloud.refresh(ctx);
            }
            ("open", _) => self.files.pick(ctx, false),
            // a starter project from the community site (the empty board's Next card): opens like "Open in GCarve"
            ("sample", slug) if !slug.is_empty() => {
                self.cloud.community_open(ctx, slug);
                self.message = i18n::t("Opening the sample project…").into();
            }
            // the showcase sign, built in (also on the web and signed out: nothing is uploaded)
            ("demo", _) => {
                if !self.staff {
                    self.cloud.event("demo");
                }
                self.open_picked(files::Picked { name: i18n::t("GCarve demo.tlp").into(), bytes: std::env::var("GCARVE_DEMO_FILE").ok().and_then(|f| std::fs::read(f).ok()).unwrap_or_else(demo_project), path: None, import: false });
                self.cam.make_it = None; // our own demo: nothing to fit
                // a first visitor sees the carved sign, not a web of toolpath lines; key 1 goes back to the drawing
                self.set_mode(Mode::Simulate);
                self.view_3d = true;
                self.view3d.show.paths = crate::view3d::ShowPaths::Hidden; // the wood, not the lines (Show in the bar brings them back; not saved)
            }
            ("import", _) => self.files.pick(ctx, true),
            ("save", _) => {
                self.save(ctx);
            }
            ("saveas", _) if Cloud::web() && self.cloud.signed_in() => {
                self.projects.show_save(&self.name.clone());
                self.cloud.refresh(ctx);
            }
            ("saveas", _) => self.save_as(),
            // a .tlpt: this drawing, board, machine, layers and toolpaths as the start of new jobs
            ("jobtemplate", _) => files::save(&format!("{}.tlpt", self.name), files::project_file(&self.canvas.doc), self.files.msg_tx.clone()),
            // File ▸ Export Vectors: the selection, or every visible vector of this sheet
            ("vexport", kind) => {
                let doc = &self.canvas.doc;
                let items = self.export_items();
                if items.is_empty() {
                    self.message = i18n::t("Nothing to export: draw or select some vectors first.").into();
                } else {
                    let (w, h) = (doc.material.w, doc.material.h);
                    let made = match kind {
                        "svg" => Ok(gcarve_core::svg::export_svg(&items, w, h).into_bytes()),
                        "pdf" => Ok(gcarve_core::pdf::export_pdf(&items, w, h)),
                        "dwg" => files::dxf_to_dwg(&gcarve_core::dxf::export_dxf(&items)),
                        _ => Ok(gcarve_core::dxf::export_dxf(&items).into_bytes()),
                    };
                    match made {
                        Ok(bytes) => files::save(&format!("{}.{kind}", self.name), bytes, self.files.msg_tx.clone()),
                        Err(e) => self.message = e,
                    }
                }
            }
            // File › Send to GBurn (laser): the selection, or every visible vector of this sheet, as SVG with its
            // layers; signed in it waits in the account (server handover.go) and GBurn opens it, else a download
            ("sendgburn", _) => {
                let items = self.export_items();
                if items.is_empty() {
                    self.message = i18n::t("Nothing to send: draw or select some vectors first.").into();
                } else {
                    let svg = gcarve_core::svg::export_svg(&items, self.canvas.doc.material.w, self.canvas.doc.material.h);
                    if self.cloud.signed_in() {
                        self.cloud.handover(ctx, "gburn", &self.name.clone(), svg);
                        self.message = i18n::t("Sending to GBurn…").into();
                    } else {
                        files::save(&format!("{}-laser.svg", self.name), svg.into_bytes(), self.files.msg_tx.clone());
                        self.message = i18n::t("Saved as SVG: import it in GBurn (sign in to send drawings straight across).").into();
                        ctx.open_url(egui::OpenUrl::new_tab("https://gburn.app/app/"));
                    }
                }
            }
            #[cfg(not(target_arch = "wasm32"))]
            ("recent", "clear") => {
                files::clear_recent();
                self.recent.clear();
            }
            #[cfg(not(target_arch = "wasm32"))]
            ("recent", i) => {
                if let Some(p) = i.parse::<usize>().ok().and_then(|i| self.recent.get(i)).cloned() {
                    self.files.open_path(std::path::Path::new(&p));
                }
            }
            ("post", pid) => {
                let doc = &mut self.canvas.doc;
                doc.checkpoint();
                doc.material.post = pid.to_string();
                self.canvas.mutated();
                self.message = i18n::tf("Post-processor: {posts}", &[("posts", &(self.posts.all().into_iter().find(|(p, _)| p.id == pid).map(|(p, _)| p.name).unwrap_or_else(|| pid.into())))]);
            }
            ("about", _) => self.about_open = true,
            ("mcp", _) if !Cloud::web() => self.mcp.open = true,
            ("guide", _) => self.guide.open = true,
            ("shortcuts", _) => self.guide.open_for("shortcuts"),
            ("manage", _) => self.cloud.open_web(ctx, "/dashboard/"),
            ("admin", _) => self.cloud.open_web(ctx, "/admin/"),
            ("control", what) => self.control(what),
            ("cutwidth", _) => self.canvas.show_width = !self.canvas.show_width,
            ("showsim", _) => {
                if self.mode == Mode::Simulate {
                    self.set_mode(Mode::Design);
                } else {
                    self.show_sim = !self.show_sim; // Qt View ▸ Show Simulation: the overlay, mode unchanged
                }
            }
            ("sim", "restart") => {
                self.player.pause();
                self.player.seek(0.0, ctx);
            }
            ("opedit", "") | ("opdelete", "") => match self.shell.op_sel {
                Some(i) => self.shell.push(format!("{head}:{i}")),
                None => self.message = i18n::t("Select a toolpath first (Toolpaths tab)").into(),
            },
            ("opselect", v) => {
                if let Some(op) = v.parse::<usize>().ok().and_then(|i| self.canvas.doc.ops.get(i)) {
                    self.canvas.sel = self.canvas.doc.op_shape_ids(op).into_iter().collect(); // Qt selectOpShapes
                    self.canvas.sel_changed();
                }
            }
            ("savecloud", _) => self.save_to_cloud(ctx),
            ("cloud", _) => {
                if self.cloud.signed_in() { self.projects.show(&self.name.clone()); self.cloud.refresh(ctx) } else { self.account.open = true }
            }
            ("account", _) => self.account.open = true,
            ("shares", _) => {
                if self.cloud.signed_in() {
                    self.shares_open = true;
                    self.cloud.fetch_shares(ctx);
                } else {
                    self.account.open = true;
                }
            }
            ("undo" | "redo", _) => {
                let was = self.cam.op.as_ref().and_then(|d| d.index).map(|i| (i, self.canvas.doc.ops.get(i).cloned(), self.canvas.doc.ops.len()));
                if head == "undo" { self.canvas.undo() } else { self.canvas.redo() }
                // the open form edits a toolpath by its number: gone or another one now, and OK would write over it
                if was.is_some_and(|(i, op, n)| n != self.canvas.doc.ops.len() || op.as_ref() != self.canvas.doc.ops.get(i)) {
                    self.cam.op = None;
                }
            }
            ("export", _) => {
                self.full_gen();
                self.start_export(false, pipeline::Pick::shown(&self.canvas.doc).keep, None);
            }
            ("exportgroup", g) => {
                self.full_gen();
                // a folder's Export button: only its toolpaths are ticked, without the ones switched off; all of them when
                // the whole folder is off (#415 was told: one folder per toolpath, and has them switched off)
                let ops = &self.canvas.doc.ops;
                let any = ops.iter().any(|o| o.op_group == g && o.visible);
                let keep = ops.iter().map(|o| o.op_group == g && (o.visible || !any)).collect();
                self.start_export(false, keep, Some(g.to_string()));
            }
            // a toolpath's own menu: this one, switched off or not
            ("exportop", i) => {
                self.full_gen();
                let i = i.parse().unwrap_or(usize::MAX);
                if i < self.canvas.doc.ops.len() {
                    self.start_export(false, (0..self.canvas.doc.ops.len()).map(|k| k == i).collect(), None);
                }
            }
            // ---- CAM dialogs / simulation ----
            ("aircut", _) => {
                self.full_gen();
                self.start_export(true, pipeline::Pick::shown(&self.canvas.doc).keep, None);
            }
            ("previewimage", _) => {
                self.full_gen();
                match self.gen.as_ref().and_then(|g| crate::setupsheet::preview_png(&self.canvas.doc, g, 4_000_000)) {
                    Some(bytes) => files::save(&format!("{}_preview.png", self.name), bytes, self.files.msg_tx.clone()),
                    None => self.message = i18n::t("Nothing to preview: add a toolpath first.").into(),
                }
            }
            ("cutreport", _) => {
                let doc = &self.canvas.doc;
                let html = gcarve_core::cutreport::html(doc, &self.name, &|v| format!("{} {}", crate::units::text(doc, v), crate::units::name(doc)));
                self.message = crate::setupsheet::open_page(&format!("{}_cut_report.html", self.name), &html, i18n::t("Cut report"));
            }
            ("setupsheet", _) => {
                self.full_gen();
                if let Some(html) = self.shown_setup_sheet() {
                    self.message = crate::setupsheet::open(&self.name, &html);
                }
            }
            ("tools", _) => self.cam.tools = Some(dialogs::tools::ToolsDialog::new(&self.canvas.doc, 0)),
            ("posts", _) => self.cam.posts = Some(dialogs::posts::PostsDialog::default()),
            ("templates", _) => {
                self.templates.reload();
                self.cam.templates = Some(dialogs::templates::TemplatesDialog::new(&self.name));
            }
            // ("job": the guide's "Do it" for the work offset, rotary, park, merge, turning and rounding topics)
            ("board" | "job", _) => self.cam.job = Some(dialogs::job::JobDialog::new(&self.canvas.doc)),
            ("machine", _) => {
                let mut d = dialogs::job::JobDialog::new(&self.canvas.doc);
                d.browser.show(self.canvas.doc.material.machine.as_ref());
                d.machine_only = true;
                self.cam.job = Some(d);
            }
            ("reliefs" | "relief", arg) => {
                // "relief:<id>" opens it at that model (double-click on the drawing, Properties › Settings…)
                let cur = arg.parse::<i32>().ok().and_then(|id| self.canvas.doc.reliefs.iter().position(|r| r.id == id)).unwrap_or(0);
                self.cam.relief = Some(dialogs::relief::ReliefDialog::at(cur));
            }
            ("importstl", _) => self.files.pick_into(ctx, i18n::t("3D models (.stl .3mf .obj .step)"), crate::files::MODEL_EXTS, "stl"),
            ("importgcode", _) => self.files.pick_into(ctx, "G-code", files::GCODE_EXTS, "gcode"),
            ("shapes", _) => self.cam.shapes = Some(dialogs::shapes::ShapesDialog::new(&self.canvas.doc)),
            ("boardphoto", "toggle") => {
                if let Some(b) = self.canvas.board_photo.as_mut() {
                    b.show = !b.show;
                }
            }
            ("boardphoto", "remove") => self.canvas.board_photo = None,
            ("halftone", _) => self.files.pick_into(ctx, crate::i18n::t("Picture for the halftone (PNG, JPEG, WebP)"), files::IMAGE_EXTS, "halftone"),
            ("boardphoto", _) => self.files.pick_into(ctx, crate::i18n::t("Photo of the board (PNG, JPEG, WebP)"), files::IMAGE_EXTS, "boardphoto"),
            ("picture", "edit") => self.cam.picture = dialogs::picture::PictureDialog::for_sheet(&self.canvas.doc),
            ("picture", _) => self.files.pick_into(ctx, i18n::t("Picture to draw over (PNG, JPEG, WebP)"), files::IMAGE_EXTS, "picture"),
            ("trace", _) => self.files.pick_into(ctx, crate::i18n::t("Images (.png, .jpg, .webp)"), files::IMAGE_EXTS, "image"),
            ("prefs", _) => self.cam.prefs_open = true,
            ("keymap", _) => self.cam.keys_open = true,
            ("vars", _) => self.cam.vars = Some(Default::default()),
            ("var", "add") => {
                self.canvas.add_variable();
                self.cam.vars = Some(Default::default());
            }
            ("link", _) if self.canvas.sel.len() == 2 => self.cam.constraint = Some(dialogs::vars::ConstraintDialog::new(&self.canvas)),
            ("link", _) => self.message = i18n::t("Select exactly two shapes to link").into(),
            #[cfg(not(target_arch = "wasm32"))]
            ("jobs", _) => {
                self.jobs.refresh();
                self.cam.jobs = Some(dialogs::jobs::JobsDialog::default());
            }
            ("watch", _) => {
                self.show_sim = true; // Qt simulatePlayback: stays in the current mode
                self.watch_pending = true;
            }
            ("view3d", _) => {
                self.set_mode(Mode::Simulate);
                self.view_3d = !self.view_3d;
            }
            ("spacemouse", _) => crate::spacemouse::connect(true),
            ("sign", _) => self.cam.sign = Some(dialogs::sign::SignDialog::new(&self.canvas.doc)),
            ("tray", _) => self.cam.tray = Some(dialogs::tray::TrayDialog::new(&self.canvas.doc)),
            ("doors", _) => self.cam.doors = Some(dialogs::doors::DoorDialog::new(&self.canvas.doc)),
            ("cutplan", _) => self.cam.cutplan = Some(dialogs::cutplan::CutPlanDialog::new(&self.canvas.doc)),
            ("cabinet", _) => self.cam.cabinet = Some(dialogs::cabinet::CabinetDialog::new(&self.canvas.doc)),
            ("clock", _) => self.cam.clock = Some(dialogs::clock::ClockDialog::new(&self.canvas.doc)),
            ("spoilboard", _) => self.cam.spoil = Some(dialogs::spoilboard::SpoilDialog::new(&self.canvas.doc)),
            ("makeit", _) => self.cam.make_it = Some(dialogs::community::MakeIt::new(&self.canvas.doc, &self.name)),
            ("community", _) => ctx.open_url(egui::OpenUrl::new_tab("https://gworkshop.app/projects/")),
            ("shareproject", _) => {
                if self.cloud.signed_in() {
                    self.share_project = Some(dialogs::share::ShareBox::opened());
                } else {
                    self.account.reason = i18n::t("Sign in (free) to send a project to someone else's GCarve.").into();
                    self.account.open = true;
                }
            }
            ("communityshare", _) => {
                if self.cloud.signed_in() {
                    self.cam.share = Some(dialogs::community::ShareDialog::new(&self.canvas.doc, &self.name));
                } else {
                    self.account.reason = i18n::t("Sign in to share a project with the GCarve community.").into();
                    self.account.open = true;
                }
            }
            ("donate", _) => ctx.open_url(egui::OpenUrl::new_tab("https://gcarve.app/donate/")),
            ("website", _) => ctx.open_url(egui::OpenUrl::new_tab("https://gcarve.app/")),
            ("manual", _) => {
                let l = gcarve_ui::i18n::current();
                let at = if l == "en" { String::new() } else { format!("/{l}") }; // the manual is in every app language
                ctx.open_url(egui::OpenUrl::new_tab(format!("https://gcarve.app{at}/docs/")))
            }
            ("download", _) => ctx.open_url(egui::OpenUrl::new_tab("https://gcarve.app/download/")),
            ("support", _) => ctx.open_url(egui::OpenUrl::new_tab("https://gcarve.app/support/?from=app")),
            ("request", _) => self.help.open_report(&self.cloud, "suggestion"),
            ("bug", _) => self.help.open_report(&self.cloud, "bug"),
            ("reportproblem", _) => {
                let p = gcarve_ui::help::recent_problem(ctx.input(|i| i.time)).unwrap_or_default();
                self.help.open_problem(&self.cloud, &format!("{p}\n{}", command_trail()), false);
            }
            ("update", _) => self.help.open_update(ctx),
            ("panels", _) => self.right_open = !self.right_open,
            ("resetlayout", _) => {
                // the stock interface again: tabs in their order, both side columns shown, every list unfolded
                self.shell.tab_order = [0, 1, 2];
                crate::store::remove("taborder");
                gcarve_ui::rail::reset_order(&mut self.shell.rail_order);
                (self.left_open, self.right_open) = (true, true);
                self.shell.folded.clear();
                self.status = i18n::t("The layout is back to how it started.").into();
            }
            ("rail", "toggle") => self.left_open = !self.left_open,
            ("snap", "toggle") => self.canvas.snap = !self.canvas.snap,
            ("units", u) => {
                if let Some(v) = [("in", crate::units::BARE[0]), ("ft", crate::units::BARE[1]), ("mm", crate::units::BARE[2])].iter().find(|(n, _)| *n == u).map(|(_, v)| *v) {
                    self.canvas.doc.bare_unit_in = v;
                    self.canvas.touch();
                }
            }
            ("quit", _) => {
                (self.quitting, self.quit_frame) = (true, self.frame); // macOS: a real quit, not the close button
                ctx.send_viewport_cmd(egui::ViewportCommand::Close); // macOS app menu › Quit: unsaved tabs are asked about
            }
            ("fold", "right") => self.right_open = false,
            ("rail", "fold") => self.left_open = false,
            ("rail", "labels") => gcarve_ui::rail::set_labels(!gcarve_ui::rail::labels()),
            ("rail", wide @ ("wide" | "narrow")) => {
                self.shell.rail_wide = wide == "wide";
                crate::store::save("rail-wide", if self.shell.rail_wide { "1" } else { "0" });
            }
            ("palette", _) => self.palette.open(ctx),
            ("mode", "Design") => self.set_mode(Mode::Design),
            ("tab", "toolpaths") => {
                self.shell.side_tab = 2; // no Toolpaths mode any more: key 2 shows the inspector's Toolpaths tab
                self.right_open = true;
            }
            ("mode", "Simulate") | ("sim", _) => self.set_mode(Mode::Simulate),
            ("tool", "text") => {
                self.canvas.set_tool(Tool::Text);
                self.dialogs.request(Request::Text(false), &self.canvas); // Qt: the Text tool opens the dialog
            }
            ("tool", t) => match Tool::ALL.iter().find(|(tool, _, _)| tool_id(*tool) == format!("tool:{t}")) {
                Some((tool, _, _)) => self.canvas.set_tool(*tool),
                None => self.message = format!("{id}: no such tool"),
            },
            // edit / vector ops (tools.rs, edit_ops.rs, popups.rs)
            ("cut", _) => self.canvas.cut(ctx),
            ("copy", _) => self.canvas.copy(ctx),
            ("paste", _) => {
                let clip = self.canvas.clip.clone();
                self.canvas.paste(&clip);
            }
            ("clone", _) => self.canvas.duplicate(),
            ("selectall", _) => self.canvas.select_all(),
            ("group", "") => self.canvas.group_selection(),
            ("ungroup", _) => self.canvas.ungroup_selection(),
            ("group", "toggle") if self.canvas.selection_has_group() => self.canvas.ungroup_selection(),
            ("group", "toggle") => self.canvas.group_selection(),
            ("fliph", _) => self.canvas.flip(true),
            ("flipv", _) => self.canvas.flip(false),
            ("mirror", v) => self.canvas.mirror_copy(v != "up"),
            ("rotate", _) => self.canvas.rotate90(),
            ("centre", _) => self.canvas.align_selection("center"),
            ("weld", _) => self.canvas.weld_selection(),
            ("subtract", _) => self.canvas.subtract_selection(),
            ("intersect", _) => self.canvas.intersect_selection(),
            ("join", _) => self.canvas.join_selection(),
            ("tour", v) => {
                self.shell.tour.dismissed = v == "hide";
                self.shell.tour.save();
            }
            ("validate", _) => self.canvas.check_vectors(),
            ("surface", _) => {
                let id = self.canvas.add_surface_rect();
                self.cam.op = Some(dialogs::op::OpDialog::surface(&self.canvas.doc, id));
            }
            ("extend", _) => self.canvas.extend_selection(),
            ("distort", "4") => self.canvas.distort_four_corners(),
            ("distort", n) => self.canvas.distort_selection(n == "2"),
            ("fitcurves", v) => self.canvas.fit_curves_selection(v.parse().unwrap_or(0.005)),
            ("simplify", v) => self.canvas.simplify_selection(v.parse().unwrap_or(0.005)),
            ("close", _) => self.canvas.close_selection(),
            ("offset", _) => self.dialogs.request(Request::Offset, &self.canvas),
            ("dogbone", _) => self.dialogs.request(Request::Dogbone, &self.canvas),
            ("selector", _) => self.dialogs.request(Request::Selector, &self.canvas),
            ("vtexture", _) => self.dialogs.request(Request::Texture, &self.canvas),
            ("plates", _) => self.dialogs.request(Request::Plates, &self.canvas),
            ("shelfpins", _) => self.dialogs.request(Request::Pins, &self.canvas),
            ("boxmaker", _) => self.dialogs.request(Request::BoxMaker, &self.canvas),
            ("puzzle", _) => self.dialogs.request(Request::Puzzle, &self.canvas),
            ("inlay", _) => self.dialogs.request(Request::Inlay, &self.canvas),
            ("suggest", _) => self.dialogs.request(Request::Suggest, &self.canvas),
            ("hinge", _) => self.dialogs.request(Request::Hinge, &self.canvas),
            ("joinery", _) => self.dialogs.request(Request::Joinery, &self.canvas),
            ("stencil", _) => self.dialogs.request(Request::Stencil, &self.canvas),
            ("qr", _) => self.dialogs.request(Request::Qr, &self.canvas),
            ("rotarylayout", _) => self.dialogs.request(Request::RotaryLayout, &self.canvas),
            ("align", _) => self.dialogs.request(Request::Align, &self.canvas),
            ("array", _) => self.dialogs.request(Request::Array, &self.canvas),
            ("nest", _) => self.dialogs.request(Request::Nest, &self.canvas),
            ("text", "curve") => self.dialogs.request(Request::Text(true), &self.canvas),
            ("text", "edit") => {
                let t = self.canvas.selected_text();
                if t != 0 { self.dialogs.request(Request::EditText(t), &self.canvas) }
            }
            ("text", "curves") => self.canvas.convert_text_to_curves(),
            ("paths", v) => {
                // "" toggles; off / picked / all = the Toolpaths tab's Show switch
                (self.show_paths, self.all_paths) = match v {
                    "off" => (false, self.all_paths),
                    "picked" => (true, false),
                    "all" => (true, true),
                    _ => (!self.show_paths, self.all_paths),
                };
                self.canvas.show_paths = self.show_paths;
                crate::store::save("show-paths", if self.show_paths { "1" } else { "0" });
                crate::store::save("design-all-paths", if self.all_paths { "1" } else { "0" });
            }
            ("allpaths", _) => {
                self.all_paths = !self.all_paths;
                crate::store::save("design-all-paths", if self.all_paths { "1" } else { "0" });
            }
            // while simulating, the same button turns the carved board (it did nothing there: ticket #236)
            ("design3d", _) if self.simulating() => self.view_3d = !self.view_3d,
            ("design3d", _) => {
                self.shell.design3d = !self.shell.design3d && !self.canvas.doc.reliefs.is_empty();
                if self.shell.design3d {
                    self.mode = Mode::Design;
                }
            }
            ("allsheets", _) => {
                self.all_sheets = !self.all_sheets;
                crate::store::save("all-sheets", if self.all_sheets { "1" } else { "0" });
                self.canvas.all_sheets = self.all_sheets;
                self.canvas.zoom_fit();
                self.message = if !self.all_sheets {
                    i18n::t("One sheet at a time: the tabs below switch sheets").into()
                } else if self.canvas.doc.sheets.len() > 1 {
                    i18n::t("All sheets: click a sheet to work on it, drag vectors onto another sheet to move them there").into()
                } else {
                    i18n::t("All sheets: add a sheet (+ by the tabs) and they show side by side").into()
                };
            }
            ("width", _) => self.canvas.show_width = !self.canvas.show_width,
            ("startcard", "close") => self.canvas.card_closed = true,
            ("guides", "clear") => {
                self.canvas.doc.guides.clear();
                self.canvas.touch();
            }
            ("grid", "toggle") => self.cam.prefs.synced.grid.show ^= true,
            ("rulers", "toggle") => {
                self.cam.prefs.synced.grid.rulers ^= true;
                self.canvas.grid.rulers = self.cam.prefs.synced.grid.rulers;
                self.canvas.view = None; // refit beside / without the rulers
            }
            ("snap", "settings") => egui::Popup::open_id(ctx, shell::snap_popup()),
            ("startcard", _) => {
                self.cam.prefs.start_card = !self.cam.prefs.start_card;
                self.cam.prefs.save();
            }
            ("ops", v) => {
                for op in &mut self.canvas.doc.ops {
                    op.visible = v == "showall";
                }
                self.canvas.dirty = true; // what is switched off stays out of the G-code: worth saving
                self.canvas.rev += 1;
            }
            ("delete", _) => self.canvas.delete_selected(),
            ("select", v) => {
                self.canvas.sel = v.parse().into_iter().collect();
                self.canvas.sel_changed();
            }
            ("zoom", "in") => self.zoom_by(1.25),
            ("zoom", "out") => self.zoom_by(0.8),
            ("zoom", "board") => {
                // not `view = None`: an unset view fits the shapes first
                let r = self.canvas.last_rect;
                if r.is_positive() { self.canvas.zoom_board(r) } else { self.canvas.view = None }
            }
            ("zoom", "fit") => self.canvas.zoom_fit(),
            ("zoom", v) => {
                if let (Some(view), Ok(pct)) = (self.canvas.view.as_ref(), v.parse::<f32>()) {
                    let k = pct / 100.0 * 96.0 / view.zoom;
                    self.zoom_by(k);
                }
            }
            ("sheet", "add") => self.canvas.add_sheet(),
            // Two-sided job: a new sheet with the same board and a mirrored copy of the vectors (the selection, or
            // everything on this sheet), so cuts made after flipping the board line up with the first side.
            ("sheet", v @ ("back-lr" | "back-tb")) => {
                let lr = v == "back-lr";
                let doc = &mut self.canvas.doc;
                doc.checkpoint();
                doc.sync_sheet();
                let from = doc.active_sheet;
                let (w, h) = (doc.material.w, doc.material.h);
                let flip = if lr { gcarve_core::geom::Affine { a: -1.0, d: 1.0, e: w, ..Default::default() } } else { gcarve_core::geom::Affine { a: 1.0, d: -1.0, f: h, ..Default::default() } };
                let picked = &self.canvas.sel;
                let copies: Vec<(gcarve_core::geom::Contour, i32)> = doc.shapes.iter().filter(|s| s.sheet == from && (picked.is_empty() || picked.contains(&s.id))).map(|s| (gcarve_core::geom::transformed(&s.c, &flip), s.layer)).collect();
                let back_name = i18n::tf("Back of {sheet}", &[("sheet", &crate::shell::sheet_name(doc, from as usize))]);
                doc.sheets.push(gcarve_core::document::Material { name: back_name, back_of: Some((from, lr)), ..doc.material.clone() });
                doc.set_active_sheet(doc.sheets.len() as i32 - 1);
                let n = copies.len();
                self.canvas.sel = copies.into_iter().map(|(c, layer)| doc.add(c, Some(layer))).collect();
                self.canvas.mutated();
                self.message = i18n::tf("Back side = Sheet {sheets} ({n} mirrored). Cut side 1, flip the board {bottom}, cut this sheet.", &[("sheets", &(self.canvas.doc.sheets.len())), ("n", &n), ("bottom", &(if lr { i18n::t("left to right") } else { i18n::t("top to bottom") }))]);
            }
            ("sheet", "remove") => {
                let doc = &mut self.canvas.doc;
                if doc.sheets.len() > 1 {
                    doc.checkpoint();
                    doc.remove_sheet(doc.active_sheet);
                    self.canvas.touch();
                }
            }
            // the sheet tab's menu: "<sheet>" or "<sheet>:<more>"
            ("sheetmenu", v) => {
                let mut it = v.split(':');
                let (what, j) = (it.next().unwrap_or(""), it.next().and_then(|j| j.parse::<usize>().ok()));
                let n = self.canvas.doc.sheets.len();
                let Some(j) = j.filter(|&j| j < n.max(1)) else { return };
                match what {
                    "board" => {
                        self.canvas.go_to_sheet(j);
                        self.run(ctx, "board");
                    }
                    "add" => {
                        self.canvas.add_sheet(); // checkpoint, the new sheet is the active one, last in the list
                        let last = self.canvas.doc.sheets.len() - 1;
                        self.canvas.doc.move_sheet(last, j + 1);
                        self.canvas.go_to_sheet(j + 1);
                    }
                    "duplicate" => self.canvas.duplicate_sheet(j),
                    "move" => {
                        if let Some(to) = it.next().and_then(|t| t.parse::<usize>().ok()).filter(|&t| t < n && t != j) {
                            self.canvas.doc.checkpoint();
                            self.canvas.doc.move_sheet(j, to);
                            self.canvas.mutated();
                        }
                    }
                    "back-lr" | "back-tb" => {
                        self.canvas.go_to_sheet(j);
                        self.run(ctx, &format!("sheet:{what}"));
                    }
                    "remove" if n > 1 => {
                        self.canvas.doc.checkpoint();
                        self.canvas.doc.remove_sheet(j as i32);
                        self.canvas.sel.clear();
                        self.canvas.touch();
                    }
                    _ => {}
                }
            }
            ("sheetname", v) => {
                // "<sheet>:<name>" from the sheet tabs (empty name = back to "Sheet N")
                if let Some((j, name)) = v.split_once(':').and_then(|(j, n)| j.parse::<usize>().ok().map(|j| (j, n))) {
                    if j < self.canvas.doc.sheets.len().max(1) && self.canvas.doc.sheet_name(j) != name {
                        self.canvas.doc.checkpoint();
                        self.canvas.doc.set_sheet_name(j, name);
                        self.canvas.touch();
                    }
                }
            }
            ("sheet", "next") => {
                let doc = &mut self.canvas.doc;
                if !self.canvas.sel.is_empty() && doc.sheets.len() > 1 {
                    let to = (doc.active_sheet + 1) % doc.sheets.len() as i32;
                    doc.checkpoint();
                    for id in self.canvas.sel.clone() {
                        if let Some(s) = doc.find_mut(id) { s.sheet = to }
                    }
                    self.canvas.mutated();
                }
            }
            ("sheet", v) => {
                if let Ok(i) = v.parse::<i32>() {
                    if self.canvas.showing_all_sheets() && (0..self.canvas.doc.sheets.len() as i32).contains(&i) {
                        self.canvas.switch_sheet_keep_view(i as usize); // all sheets shown: nothing moves on screen
                        return;
                    }
                    self.canvas.go_to_sheet(i.max(0) as usize);
                    self.canvas.show_board_if_lost();
                }
            }
            ("layersel", v) => {
                if let Ok(i) = v.parse::<i32>() {
                    self.canvas.select_layer_shapes(i);
                    self.message = i18n::tf("Selected {sel} vector(s) on the layer", &[("sel", &(self.canvas.sel.len()))]);
                }
            }
            ("layerop", v) => {
                // "layer:kind": a toolpath for the whole layer
                let mut it = v.split(':').map(|x| x.parse::<usize>().ok());
                if let (Some(Some(l)), Some(Some(k))) = (it.next(), it.next()) {
                    if let Some(&kind) = inspector::KIND_TYPES.get(k) {
                        self.cam.op = Some(dialogs::op::OpDialog::new_for_layer(&self.canvas.doc, kind, l as i32));
                    }
                }
            }
            ("layer", "add") => self.canvas.add_layer(),
            ("layer", "remove") => self.canvas.remove_layer(self.canvas.doc.active_layer),
            // one way to make an inlay: the wizard, with the plug on its own sheet (inbox #388). Inlay toolpaths in
            // older drawings still open in their own form and cut as before
            ("kind", "5") => self.dialogs.request(Request::Inlay, &self.canvas),
            ("kind", v) => {
                let k = v.parse::<usize>().unwrap_or(0);
                let sel: Vec<i32> = self.canvas.sel.iter().copied().collect();
                if let Some(&kind) = inspector::KIND_TYPES.get(k) {
                    self.cam.op = Some(dialogs::op::OpDialog::new(&self.canvas.doc, kind, &sel));
                }
            }
            ("opedit", v) => {
                // "opedit:<i>:tabs" also starts placing tabs on the drawing
                let (v, tabs) = v.strip_suffix(":tabs").map_or((v, false), |v| (v, true));
                if let Some(i) = v.parse::<usize>().ok().filter(|&i| i < self.canvas.doc.ops.len()) {
                    let sel: Vec<i32> = self.canvas.sel.iter().copied().collect();
                    let mut d = dialogs::op::OpDialog::edit(&self.canvas.doc, i, &sel);
                    d.place_tabs = tabs;
                    if tabs {
                        self.canvas.fit_sel_in = 3; // once the form has taken its side of the window
                    }
                    self.cam.op = Some(d);
                    self.shell.op_sel = Some(i);
                }
            }
            ("opdelete", v) => {
                if let Ok(i) = v.parse::<usize>() {
                    if i < self.canvas.doc.ops.len() {
                        self.canvas.doc.checkpoint();
                        let op = self.canvas.doc.ops.remove(i);
                        // its folder stays in the list when this was the last toolpath in it (ticket #269)
                        if !op.op_group.is_empty() && !self.canvas.doc.ops.iter().any(|o| o.op_group == op.op_group) {
                            self.shell.empty_folders.insert(op.op_group);
                        }
                        self.shell.op_sel = None;
                        self.canvas.touch();
                    }
                }
            }
            _ => self.message = format!("{id}: not available yet in this build"),
        }
    }
}

impl eframe::App for App {
    /// a normal quit (unsaved work was asked about) leaves no recovery copy behind; a crash does
    #[cfg(not(target_arch = "wasm32"))]
    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        if !self.keeps_safety_copy() {
            crate::recover::clear();
        }
        gcarve_ui::help::relaunch(); // after an update: the new version starts as this one goes
        end_process_on_mac();
    }
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.shell.take_requests(ui.ctx());
        crate::units::take_suggest_keys(ui.ctx()); // before any text box sees Tab / ↓ / ↑ (variable suggestions)
        let ctx = ui.ctx().clone();
        self.frame += 1;
        #[cfg(not(target_arch = "wasm32"))]
        if self.frame == 3 {
            gcarve_ui::softgl::drew(); // two frames have been painted (ui runs before each paint)
        }
        self.canvas.bottom_inset = if self.mode == Mode::Simulate { 56.0 } else { 0.0 };
        if crate::mouse::take_prefs_request() {
            self.cam.prefs_open = true; // the 3D view's Mouse menu › Fine-tune…
        }
        #[cfg(target_arch = "wasm32")]
        self.smoke_test(&ctx);
        // anonymous usage counts: the app was opened; a first toolpath was added (the toolpath dialog closed with one more)
        // (a few seconds in, once the sign-in check has answered: the owner's and admins' own visits don't count)
        // the last run ended in a crash: tell the error log once (desktop; the report needs a signed-in account)
        #[cfg(not(target_arch = "wasm32"))]
        if self.cloud.checked && self.cloud.signed_in() {
            if let Some(c) = crate::store::load("crash.txt") {
                self.cloud.report("crash", c.trim());
                crate::store::remove("crash.txt");
            }
        }
        if !self.counted_open && ctx.input(|i| i.time) > 4.0 {
            self.counted_open = true;
            self.staff = self.cloud.user.as_ref().is_some_and(|u| u.role == "admin" || u.role == "superadmin");
            if !self.staff {
                self.cloud.event("open");
            }
        }
        if self.staff {
            self.counted_toolpath = true; // nothing else of theirs is counted either
        }
        // phones and narrow windows: start with the side panel folded so the drawing gets the width (the arrow at
        // its edge opens it); once per start, the user's own choice stands after that
        if self.frame == 2 && ctx.content_rect().width() < 760.0 {
            self.right_open = false;
            self.left_open &= ctx.content_rect().width() >= 600.0; // phones: the tool column folds too
            self.canvas.view = None; // fit the board into the wider canvas
        }
        // where first visits stop (web, anonymous counts; owner 2026-11-14): each step once per visit
        if std::mem::take(&mut self.canvas.drew) {
            self.step("draw");
        }
        if self.cam.op.is_some() {
            self.step("opdialog");
        }
        // after a toolpath of their own (the demo opens in Simulate and has its own count)
        if self.counted_toolpath && self.simulating() {
            self.step("simulate");
        }
        if self.counted_toolpath && self.export.is_some() {
            self.step("exportdialog");
        }
        let n_ops = self.canvas.doc.ops.len();
        if self.cam.op.is_some() {
            self.ops_before = Some(n_ops);
        } else if let Some(before) = self.ops_before.take() {
            if n_ops > before && !std::mem::replace(&mut self.counted_toolpath, true) {
                let kind = self.canvas.doc.ops.last().map_or(String::new(), |o| format!("{:?}", o.kind));
                self.cloud.event_detail("toolpath", &kind);
            }
        }
        // screenshots of the signed-in look with a made-up account (no real one on the screen): GCARVE_SHOT_ACCOUNT=pro|free
        #[cfg(all(feature = "screenshot", not(target_arch = "wasm32")))]
        if let Ok(plan) = std::env::var("GCARVE_SHOT_ACCOUNT") {
            self.cloud.user = Some(gcarve_ui::cloud::User { email: "maker@example.com".into(), role: "user".into() });
            self.cloud.ent.plan = plan;
        }
        #[cfg(all(feature = "screenshot", not(target_arch = "wasm32")))]
        crate::shot::tick(&ctx, self.frame);
        #[cfg(all(feature = "screenshot", not(target_arch = "wasm32")))]
        self.movie_tick(&ctx);
        self.canvas.show_paths = self.show_paths; // a new or switched-to drawing gets this device's choice
        let draft = self.cam.op.as_ref().and_then(|d| d.draft(&self.canvas.doc));
        let now = ctx.input(|i| i.time);
        if self.edit_seen.0 != self.canvas.rev || self.edit_seen.1 != draft {
            self.edit_seen = (self.canvas.rev, draft.clone());
            self.edit_at = now;
        }
        // only what is on screen is worked out, and while drawing only once the edits pause
        let n = self.canvas.doc.ops.len() + usize::from(matches!(draft, Some((None, _))));
        let (mut want, urgent) = self.paths_wanted(draft.as_ref(), n);
        // what is drawn: only what is wanted now. `want` also keeps what is already worked out, and drawing that too
        // left every toolpath on the drawing after a visit to Simulate or Export (UX review 2026-11-27)
        let shown = want.clone();
        // a form that changed nothing yet shows the project's own toolpath: nothing to work out again when it opens or
        // is cancelled (ticket #526: in Simulate that was every toolpath, each time)
        let draft = draft.filter(|(i, op)| i.is_none_or(|i| self.canvas.doc.ops.get(i) != Some(op)));
        let fresh = self.gen_rev == self.canvas.rev && draft == self.gen_draft;
        if fresh {
            for (w, c) in want.iter_mut().zip(&self.gen_cov) {
                *w |= *c; // keep what is already worked out
            }
        }
        let mut gen_due = want.iter().enumerate().any(|(i, &w)| w && !(fresh && self.gen_cov.get(i).copied().unwrap_or(false)));
        let pause = if self.shot { 0.0 } else { GEN_PAUSE - (now - self.edit_at) };
        self.canvas.all_paths = self.all_paths;
        self.canvas.paths_old = !fresh;
        self.canvas.paths_only = (!(urgent || self.all_paths)).then_some(shown);
        // a big drawing or a 3D toolpath can take seconds (and the web build has no second thread): work them out one
        // toolpath per frame behind a card that names it and fills a bar, so it never looks stuck (2026-11-19: a
        // Firefox user's 3D job froze the page with nothing on screen)
        let heavy = !self.shot && ((urgent && want.iter().filter(|w| **w).count() > 1) || self.canvas.doc.shapes.len() > 150 || self.canvas.doc.ops.iter().zip(&want).any(|(o, w)| *w && o.kind == gcarve_core::document::OpType::Relief));
        if self.gen_step.as_ref().is_some_and(|g| g.rev != self.canvas.rev || g.draft != draft || g.want != want) {
            self.gen_step = None; // changed while it was working: start again
        }
        // the second thread's answer: used when the drawing is still as it was sent, dropped when not (a new one starts
        // only after the old one ended, so a run of edits never piles up threads)
        let bg = cfg!(not(target_arch = "wasm32")) && !self.shot && !urgent && !self.gen_bg_off && (!crate::store::frozen() || self.gen_bg_test);
        if let Some(j) = &self.gen_job {
            let same = j.rev == self.canvas.rev && j.draft == draft && j.want == want;
            match j.rx.try_recv() {
                Ok(mut g) => {
                    self.gen_job = None;
                    if same {
                        if let Some((None, op)) = &draft {
                            g.draft_tool = op.tool;
                        }
                        self.gen = Some(g);
                        self.gen_cov = want.clone();
                        self.canvas.paths_old = false;
                        self.gen_rev = self.canvas.rev;
                        self.gen_draft = draft.clone();
                        self.canvas.gen_seq += 1;
                        gen_due = false;
                    }
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.gen_job = None;
                    self.gen_bg_off = true;
                }
                Err(_) => {}
            }
        }
        if gen_due && !urgent && pause > 0.0 {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(pause));
        } else if gen_due && bg && !self.gen_bg_off {
            self.gen_step = None; // the card's own run is not carried on beside the thread
            if self.gen_job.is_none() {
                self.gen_job = GenJob::start(ctx.clone(), &self.canvas.doc, draft.clone(), want.clone(), self.canvas.rev);
                self.gen_bg_off = self.gen_job.is_none();
            }
        } else if gen_due && heavy && self.gen_step.as_ref().is_none_or(|g| g.next < g.want.len()) {
            let step = self.gen_step.get_or_insert_with(|| GenStep::new(&self.canvas.doc, draft.clone(), want.clone(), self.canvas.rev));
            if step.started {
                step.work_one();
            }
            step.started = true; // the first frame only shows the card
            ctx.request_repaint();
        } else if gen_due {
            let done = self.gen_step.take().map(|g| g.acc);
            // while a toolpath dialog is open its unsaved settings show on the canvas
            self.gen = Some(done.unwrap_or_else(|| match &draft {
                Some((i, op)) => pipeline::regenerate_some(&with_draft(&self.canvas.doc, *i, op), &|i| want[i]),
                None => pipeline::regenerate_some(&self.canvas.doc, &|i| want[i]),
            }));
            self.gen_cov = want;
            self.canvas.paths_old = false;
            if let (Some(g), Some((None, op))) = (self.gen.as_mut(), &draft) {
                g.draft_tool = op.tool;
            }
            self.gen_rev = self.canvas.rev;
            self.gen_draft = draft;
            self.canvas.gen_seq += 1;
        }
        if self.gen_job.is_some() && gen_due {
            egui::Area::new(egui::Id::new("gen-bg")).anchor(egui::Align2::CENTER_BOTTOM, [0.0, -44.0]).interactable(false).show(&ctx, |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(i18n::t("Generating toolpaths…"));
                    });
                });
            });
        }
        if let Some(g) = &self.gen_step {
            let p = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::new("gen-wait")));
            let title = g.now_on().map_or_else(|| i18n::t("Generating toolpaths…").to_string(), |name| i18n::tf("Working out “{name}”…", &[("name", &name)]));
            busy_card(&p, ctx.content_rect(), &title, Some(g.progress()));
        }
        // /app/?share=1: 1 = start, 2 = sign-in box shown, 3 = project list shown (waiting for a project to open)
        if self.share_start > 0 && self.cloud.checked {
            if !self.cloud.signed_in() {
                if self.share_start == 1 {
                    self.account.reason = i18n::t("Sign in to share a project with the GCarve community.").into();
                    self.account.open = true;
                    self.share_start = 2;
                }
            } else if !self.canvas.doc.ops.is_empty() {
                self.share_start = 0;
                self.cam.share = Some(dialogs::community::ShareDialog::new(&self.canvas.doc, &self.name));
            } else if self.share_start < 3 {
                if !self.account.open {
                    self.projects.show(&self.name.clone());
                    self.cloud.refresh(&ctx);
                    self.message = i18n::t("Pick the project to share: it opens, then the Share box appears. A file on your computer? File › Open it first.").into();
                    self.share_start = 3;
                }
            } else if !self.projects.open && self.cloud.busy == 0 && self.opening.is_empty() {
                self.share_start = 0; // closed without opening one
                self.message = i18n::t("Open the project you want to share, then File › Share and Send › Share to Community…").into();
            }
        }
        // a project handed over in the address (GSketch › Send to GCarve): open it as soon as the account is known
        if let Some(id) = self.open_at_start.clone() {
            if self.cloud.signed_in() {
                self.open_at_start = None;
                self.reopen = None;
                self.cloud.open_version(&ctx, &id); // (`open_project`'s answer is nothing this app reads: it never opened)
            } else if self.cloud.checked {
                self.open_at_start = None;
                self.account.reason = i18n::t("Sign in to open the project GSketch sent over.").into();
                self.account.open = true;
            }
        }
        for ev in self.cloud.poll(&ctx) {
            match ev {
                // the answer belongs to the document that was sent, wherever it is now (switching tabs or opening
                // another project during a slow upload gave that one the cloud id: its next Save overwrote the first)
                Reply::SavedAt { id, name, rev } => {
                    if self.cloud_landed(&ctx, &id, &name, rev) {
                        self.save_to_cloud(&ctx);
                    }
                    self.message = i18n::tf("Saved to the cloud: {name}", &[("name", &name)]);
                }
                Reply::Stale { id, rev, updated, gone } => self.cloud_refused(&id, rev, updated, gone),
                Reply::Versions { id, list } => self.projects.on_versions(id, list),
                Reply::VersionData { name, json } => match project::load_project(&json) {
                    Ok(mut d) => {
                        dialogs::relief::rehydrate(&mut d);
                        self.open_copy(d, &name);
                        self.message = i18n::tf("Opened an earlier version of “{name}” as a copy", &[("name", &name)]);
                    }
                    Err(e) => self.message = e,
                },
                Reply::Prefs(Some(p)) => {
                    // account copy wins when it has one; an empty account gets the local settings
                    if p.as_object().is_some_and(|o| o.is_empty()) {
                        self.cloud.push_prefs(&ctx, serde_json::to_value(&self.cam.prefs.synced).unwrap_or_default());
                    } else {
                        self.cam.prefs.synced = self.cam.prefs.synced.merged(&p);
                        self.prefs_from_server = true;
                    }
                }
                Reply::Templates(list) => self.templates.on_list(list.into_iter().map(|p| p.id).collect()),
                Reply::TemplateData { id, json } => self.templates.on_data(id, &json),
                Reply::TemplatesChanged => self.templates.reload(),
                Reply::LibrarySaved { who, kind, list, rev } => {
                    if self.cloud.user.as_ref().is_some_and(|u| u.email == who) {
                        self.lib_counts |= rev.is_some();
                        // (not when the agreed list was forgotten while this was on its way: this one is older than that)
                        if rev.is_none() || crate::library::base(&who, &kind).is_some() {
                            crate::library::account_took(&who, &kind, list, rev);
                            self.lib_asked = false;
                        }
                    }
                    self.lib_answered(&who, &kind, false);
                }
                // another computer was faster: its list and this one's together go up again
                Reply::LibraryStale { who, l } => {
                    if self.cloud.user.as_ref().is_some_and(|u| u.email == who) {
                        self.lib_merge(&who, &l);
                    }
                    self.lib_answered(&who, &l.kind, true);
                }
                // (asked for by somebody who has signed out since)
                Reply::Library { who, .. } if self.cloud.user.as_ref().is_none_or(|u| u.email != who) => {}
                Reply::Library { who, kinds } => {
                    self.lib_counts = kinds.iter().any(|l| l.rev.is_some());
                    // (an answer older than what was sent since says nothing new)
                    kinds.iter().filter(|l| l.rev.zip(crate::library::base(&who, &l.kind)).is_none_or(|(r, b)| r >= b)).for_each(|l| self.lib_merge(&who, l));
                    self.lib_asked &= crate::library::KINDS.iter().any(|k| crate::library::base(&who, k).is_none());
                    self.lib_sync = [(true, false, 0); 2];
                    self.lib_ready = true; // new projects start with the merged library
                }
                Reply::Shares(l) => {
                    self.shares_open |= !l.is_empty() && self.shares.is_empty(); // new arrivals open the window once
                    self.shares = l;
                }
                Reply::Shared(m) => self.message = m,
                Reply::ShareTaken { kind, name, data: Some(d) } if kind == "project" => {
                    match project::load_project(&d.to_string()) {
                        Err(e) => {
                            self.message = e;
                            self.share_taking = 0; // it can't be opened here: it stays on the account's list
                        }
                        Ok(mut doc) => {
                            dialogs::community::not_their_shop(&mut doc, &crate::toollib::load());
                            self.open_copy(doc, &name);
                            self.message = i18n::tf("Opened “{name}”: save it to keep your own copy", &[("name", &name)]);
                            self.offer_make_it(); // another machine or bits than yours: Make It says what to change
                        }
                    }
                    self.share_arrived(&ctx);
                }
                Reply::ShareTaken { kind, name, data } => {
                    let some = data.is_some();
                    if let Some(d) = data {
                        self.message = crate::library::accept(&kind, &name, &d).unwrap_or_else(|e| {
                            self.share_taking = 0; // not saved here: it stays on the account's list
                            e
                        });
                        if kind == "bits" {
                            // also into the open project, so the Tool Library shows them now
                            self.canvas.doc.checkpoint();
                            crate::toollib::merge(&mut self.canvas.doc.tools, crate::library::bits_from(&d));
                            self.canvas.touch();
                        }
                    }
                    if some { self.share_arrived(&ctx) } else { self.cloud.fetch_shares(&ctx) }
                }
                Reply::RequestSent(r) => {
                    self.help.on_reply(r);
                }
                Reply::CommunityShared(r) => {
                    if let Some(d) = self.cam.share.as_mut() {
                        d.answered(r);
                    }
                }
                Reply::CommunityOpened { slug, title, json } => match project::load_project(&json) {
                    Ok(mut d) => {
                        dialogs::community::not_their_shop(&mut d, &crate::toollib::load());
                        dialogs::community::use_my_machine(&mut d);
                        self.open_copy(d, &title);
                        let reasons = dialogs::community::differences_here(&self.canvas.doc);
                        self.cam.make_it = Some(dialogs::community::MakeIt::new(&self.canvas.doc, &title).with_reasons(reasons));
                        self.message = i18n::tf("Opened “{title}” from gworkshop.app/projects/{slug}/", &[("title", &title), ("slug", &slug)]);
                        self.cloud.event_detail("community_open", &slug);
                    }
                    Err(e) => {
                        self.cloud.report("community open", &e);
                        self.message = e;
                    }
                },
                Reply::OpenedAt { id, name, json, rev } => match project::load_project(&json) {
                    Ok(mut d) => {
                        dialogs::relief::rehydrate(&mut d);
                        match self.reopen.take().and_then(|doc| self.tab_index(doc)) {
                            Some(i) => {
                                self.switch_tab(i); // "Use that one": in place of the drawing that was asked about
                                self.close_windows();
                            }
                            None => self.open_target(),
                        }
                        self.canvas = Canvas::with_doc(d);
                        self.canvas.hit_scale = self.cam.prefs.hit_scale();
                        self.canvas.apply_bindings();
                        self.gen_rev = self.canvas.rev.wrapping_sub(1);
                        self.project_path = None;
                        self.cloud_id = id;
                        self.cloud_rev = rev;
                        self.name = name.clone();
                        self.message = i18n::tf("Opened {name} from the cloud", &[("name", &name)]);
                        self.offer_make_it();
                    }
                    Err(e) => {
                        self.cloud.report("cloud open", &e);
                        self.message = e;
                    }
                },
                // GBurn opens it after the sign-in hand-off (the web app's own session, or the hub's for the desktop)
                Reply::HandoverSent(Ok(id)) => {
                    let base = if Cloud::web() { "" } else { "https://gworkshop.app" };
                    ctx.open_url(egui::OpenUrl::new_tab(format!("{base}/api/auth/handoff?to=https://gburn.app&next=/app/%3Fimport%3D{id}")));
                    self.message = i18n::t("Sent to GBurn: it opens in a new tab (the drawing waits there for 30 minutes)").into();
                }
                Reply::HandoverSent(Err(e)) => self.message = i18n::tf("Send to GBurn: {e}", &[("e", &e)]),
                _ => {}
            }
        }
        if self.cloud.asked && self.cloud.busy == 0 {
            // what the person asked for failed: only the projects and account windows show `error` themselves
            self.cloud.asked = false;
            if !self.cloud.error.is_empty() {
                if let Some(d) = self.cam.share.as_mut() {
                    d.failed(&self.cloud.error); // it stayed on "Sharing…"
                }
                self.reopen = None;
                self.message = self.cloud.error.clone();
                if std::mem::take(&mut self.share_taking) != 0 {
                    self.cloud.fetch_shares(&ctx); // it still waits: back on the list
                }
            }
        }
        self.sync_prefs(&ctx);
        if crate::catalog::fill_limits(&mut self.canvas.doc.tools) {
            self.gen_rev = self.canvas.rev.wrapping_sub(1); // its speed may be another one now
            self.gen_step = None;
        }
        self.recover_tick(&ctx);
        // toolpath templates: in the account on the web when signed in, else local (templates.rs)
        let account = Cloud::web() && self.cloud.signed_in();
        if account != self.templates.account || self.frame == 1 {
            self.templates.account = account;
            self.templates.reload();
        }
        for op in std::mem::take(&mut self.templates.pending) {
            self.cloud.template_op(&ctx, op);
        }
        if self.dev_measure && self.frame == 5 {
            self.canvas.set_tool(Tool::Measure);
            self.canvas.measure = vec![gcarve_core::geom::pt(1.5, 1.0), gcarve_core::geom::pt(9.25, 5.5)];
        }
        if self.canvas.tool != self.prev_tool {
            if self.canvas.tool == Tool::Measure {
                self.shell.side_tab = 0;
                self.right_open = true;
            }
            self.prev_tool = self.canvas.tool;
        }
        // the web app is open to everyone; bringing files in (open, import, drop, trace…) needs a free account
        self.files.locked.set(Cloud::web() && !self.cloud.signed_in() && !self.cloud.local());
        if self.files.wants_account.take() {
            self.account.reason = i18n::t("Create a free account (or sign in) to open and import files. Drawing, toolpaths, the simulation and G-code export work without one.").into();
            self.account.open = true;
        }
        if std::mem::take(&mut self.cloud.expired) {
            self.account.reason = i18n::t("You were signed out after a while without use. Sign in again to save or open projects; your drawing is still here.").into();
            self.account.open = true;
        }
        // no desktop licence gate: the desktop apps are free for everyone (2026-10-16), signing in is optional
        // the site can require an account for the web app too (admin overview ▸ Web app access): the same blocking box
        if Cloud::web() && self.cloud.require_signin && !self.shot && !self.cloud.local() && self.cloud.checked && !self.cloud.signed_in() && !self.account.gate {
            self.account.gate = true;
            self.account.open = true;
        }
        for m in self.files.msg_rx.try_iter() {
            if !m.is_empty() {
                self.message = m;
            }
        }
        crate::catalog::prefetch(&ctx); // web: the bit & machine database comes from the site (once)
        // opening a big file (a VCarve project, a large drawing) can take seconds, in the browser especially: the
        // "Opening…" card goes on screen for one frame first, then the file is read
        // macOS: a project double-clicked in Finder, dropped on the Dock icon or sent by "Open With"
        #[cfg(target_os = "macos")]
        {
            // Dock › Quit, log out, restart: through the app's own quit, which asks about unsaved work and waits for uploads
            gcarve_ui::macopen::hold_quit(!self.shot && (self.next_unsaved().is_some() || self.cloud.saving() || self.updating()));
            if gcarve_ui::macopen::quit_asked() {
                self.shell.push("quit");
            }
        }
        #[cfg(target_os = "macos")]
        for path in gcarve_ui::macopen::take() {
            self.files.open_path(&path);
        }
        self.opening.extend(self.files.poll(&ctx));
        if !self.opening.is_empty() {
            let big = self.opening.iter().any(|f| f.bytes.len() > 300_000);
            if !big || std::mem::replace(&mut self.open_wait, true) {
                for f in std::mem::take(&mut self.opening) {
                    self.open_picked(f);
                }
                self.open_wait = false;
            } else {
                ctx.request_repaint();
            }
        }
        if self.open_wait {
            let name = self.opening.first().map_or(String::new(), |f| f.name.clone());
            busy_card(&ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::new("opening"))), ctx.content_rect(), &crate::i18n::tf("Opening {name}…", &[("name", &name)]), None);
        }
        if !self.cloud_saving.is_empty() && self.cloud.busy == 0 { // every answer read (`saving` ends a moment before its answer is)
            // answered without a "saved" (refused, no connection, too big to send): it was only said in the projects window
            let failed = std::mem::take(&mut self.cloud_saving).into_iter().map(|s| s.name).collect::<Vec<_>>().join(", ");
            // by name: another save that worked meanwhile has cleared the error, and its "Saved" stood there alone
            self.message = i18n::tf("Not saved to your account: {name}. {why}", &[("name", &failed), ("why", &self.cloud.error)]);
        }
        self.cloud_next(&ctx);
        for (doc, rev, path) in self.files.saved_rx.try_iter().collect::<Vec<_>>() {
            self.saved_as(doc, rev, path, &ctx);
        }
        #[cfg(not(target_arch = "wasm32"))]
        if self.frame >= 2 && self.pending_dialog == "setupsheet" && self.gen.is_some() {
            self.pending_dialog.clear(); // dev: GCARVE_DIALOG=setupsheet writes the sheet (no browser) and prints its path
            let path = std::env::temp_dir().join("gcarve-shot-setup.html");
            if let Some(html) = self.shown_setup_sheet() {
                let _ = std::fs::write(&path, html);
                println!("setup sheet: {}", path.display());
            }
        }
        if self.frame >= 2 && matches!(self.pending_dialog.as_str(), "export" | "aircut") && self.gen.is_some() {
            let air = std::mem::take(&mut self.pending_dialog) == "aircut"; // dev: GCARVE_DIALOG=export|aircut, once paths exist
            self.start_export(air, pipeline::Pick::shown(&self.canvas.doc).keep, None);
        }
        // GCARVE_BOARD_PHOTO=photo.png:x1,y1,x2,y2,x3,y3,x4,y4 (corners in photo pixels, BL BR TR TL): dev, screenshots;
        // after the file given on the command line has opened
        #[cfg(not(target_arch = "wasm32"))]
        if self.frame == 4 {
            if let Ok(j) = std::env::var("GCARVE_SHEET") {
                self.shell.push(format!("sheet:{j}")); // dev: screenshots of another sheet (0-based)
            }
            // GCARVE_PICTURE=file.png: a picture to draw over, fitted on the board, its dialog open
            if let Some(bytes) = std::env::var("GCARVE_PICTURE").ok().and_then(|f| std::fs::read(f).ok()) {
                let d = &mut self.canvas.doc;
                if let Ok(img) = crate::files::picture(&bytes) {
                    let aspect = img.width() as f64 / img.height().max(1) as f64;
                    let w = d.material.w.min(d.material.h * aspect);
                    let h = w / aspect;
                    d.pictures.push(gcarve_core::document::Picture { sheet: d.active_sheet, x: 0.0, y: 0.0, w, h, opacity: 0.5, data: gcarve_core::photo::b64_encode(&bytes) });
                    self.cam.picture = dialogs::picture::PictureDialog::for_sheet(d);
                }
            }
            if let Some((f, c)) = std::env::var("GCARVE_BOARD_PHOTO").ok().and_then(|v| v.split_once(':').map(|(a, b)| (a.to_string(), b.to_string()))) {
                let n: Vec<f32> = c.split(',').filter_map(|x| x.trim().parse().ok()).collect();
                if let (Ok(bytes), 8) = (std::fs::read(&f), n.len()) {
                    self.canvas.board_photo = crate::dialogs::boardphoto::dev_photo(&bytes, &n, &self.canvas.doc);
                }
            }
        }
        if self.frame == 2 && !self.pending_dialog.is_empty() && !matches!(self.pending_dialog.as_str(), "export" | "aircut" | "setupsheet") {
            let d = std::mem::take(&mut self.pending_dialog);
            if d == "snap" {
                egui::Popup::open_id(&ctx, shell::snap_popup()); // dev: the status-bar Snap popover
            }
            #[cfg(not(target_arch = "wasm32"))]
            if d == "relief-picture" {
                if let Ok(p) = std::env::var("GCARVE_RELIEF_PIC") {
                    self.dev_relief_picture(&p);
                }
            }
            if d == "crash" || d == "problem" {
                // dev: the after-a-crash form / "Report this" with a sample problem and the status-bar button
                let sample = "panicked at gcarve-core/src/cam.rs:263:5: capacity overflow (after: open, board, tab:toolpaths)";
                if d == "crash" {
                    self.help.open_problem(&self.cloud, &format!("v{} {}: {sample}", env!("CARGO_PKG_VERSION"), std::env::consts::OS), true);
                } else {
                    self.cloud.report("open", i18n::t("Cannot open sign.svg: the file is not an SVG drawing"));
                    self.message = i18n::t("Cannot open sign.svg: the file is not an SVG drawing").into();
                }
            } else if matches!(d.as_str(), "update" | "bug" | "donate") {
                self.shell.push(&d); // dev: the Help dialogs (GCARVE_VERSION=0.1.0 shows "Update available")
            } else {
                self.cam.open_named(if d == "prefs-newdoc" { "prefs" } else { &d }, &self.canvas);
            }
        }
        // macOS: the window's close button hides GCarve and it keeps running (the Dock icon brings it back, its open
        // tabs as they were); only Quit (⌘Q, the app menu, the Dock menu) ends it (owner 2026-11-14)
        #[cfg(all(target_os = "macos", not(test)))]
        if ctx.input(|i| i.viewport().close_requested()) && !self.quitting && !self.shot {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            crate::macmenu::hide_app();
        }
        // quitting with unsaved tabs: ask for each (Qt onClosing)
        let closing = ctx.input(|i| i.viewport().close_requested());
        // (the window's own close button is no `quitting`, and a quit that ended at a Save As window left them standing)
        if (self.quitting || !self.quit_discard.is_empty()) && !closing && self.confirm.is_none() && self.after_save.is_none() && self.quit_wait.is_none() && self.frame > self.quit_frame + 2 {
            self.quitting = false; // the unsaved-work question was cancelled: the close button hides again
            self.quit_discard.clear();
        }
        let now = ctx.input(|i| i.time);
        if closing {
            self.finish_before_quit(&ctx);
        }
        // never quit under a save: the quit waits for the upload's answer, then carries on (owner 2026-12-02)
        // ponytail: after QUIT_WAIT s the save is taken for dead and the quit goes on; an unsaved drawing is still asked about below
        let busy = self.cloud.saving() || self.updating();
        self.quit_force &= busy;
        let hold = busy && !self.quit_force;
        if let Some(t) = self.quit_wait.filter(|_| !closing) {
            if hold && now - t < QUIT_WAIT {
                busy_card(&ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::new("quit-wait"))), ctx.content_rect(), i18n::t("Saving… GCarve closes when it is done"), None);
                ctx.request_repaint_after(std::time::Duration::from_millis(200));
            } else {
                (self.quit_wait, self.quit_force, self.quit_frame) = (None, hold, self.frame);
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
        if closing && !self.shot && (self.quitting || !cfg!(all(target_os = "macos", not(test)))) {
            if hold {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                self.quit_wait.get_or_insert(now);
            } else if !self.refused.is_empty() {
                // the save it waited for was refused: the question about it comes first
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                self.quitting = false;
            } else if let Some(i) = self.next_unsaved() {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                self.switch_tab(i);
                self.confirm = Some(Pending::Quit);
            }
        }
        if !self.canvas.status.is_empty() {
            self.message = std::mem::take(&mut self.canvas.status);
        }

        let has_ops = !self.canvas.doc.ops.is_empty();
        let menu = shell::MenuInfo {
            account: if self.cloud.signed_in() { crate::i18n::tf("Account ({email})…", &[("email", &self.cloud.user.as_ref().map(|u| u.email.as_str()).unwrap_or(""))]) } else { i18n::t("Sign In…").to_string() },
            signed_in: self.cloud.signed_in(),
            admin: self.cloud.user.as_ref().is_some_and(|u| u.role == "admin" || u.role == "superadmin"),
            recent: self.recent.iter().map(|p| p.rsplit(['/', '\\']).next().unwrap_or(p).to_string()).collect(),
            sim: self.simulating(),
            view_3d: self.view_3d,
            start_card: self.cam.prefs.start_card,
            show_grid: self.cam.prefs.synced.grid.show,
            rulers: self.cam.prefs.synced.grid.rulers,
            design3d: self.shell.design3d,
        };
        self.shortcuts(&ctx, &menu, has_ops);
        self.canvas.keys(&ctx); // delete, escape, nudge, clipboard (canvas.rs)
        #[cfg(all(target_os = "macos", not(test)))]
        let native = {
            self.mac_menu.update(&ctx, &self.canvas, &menu, self.left_open, self.right_open, has_ops);
            while let Some(id) = self.mac_menu.take() {
                self.shell.push(&id);
            }
            true
        };
        #[cfg(not(all(target_os = "macos", not(test))))]
        let native = false;
        shell::menu_bar(ui, &mut self.shell, &self.canvas, &menu, self.left_open, self.right_open, has_ops, native);
        let dirty = if self.canvas.dirty { "• " } else { "" };
        #[cfg(not(target_arch = "wasm32"))]
        let job = self.project_path.as_ref().and_then(|p| self.jobs.job_for(p)).and_then(|j| j.file_name().map(|n| format!("{} › ", n.to_string_lossy()))).unwrap_or_default();
        #[cfg(target_arch = "wasm32")]
        let job = String::new();
        let title = if self.canvas.doc.sheets.len() > 1 { format!("{dirty}{job}{} · {}", self.name, crate::shell::sheet_name(&self.canvas.doc, self.canvas.doc.active_sheet.max(0) as usize)) } else { format!("{dirty}{job}{}", self.name) };
        let window_title = format!("{dirty}{} — GCarve", self.name);
        if window_title != self.title {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(window_title.clone()));
            self.title = window_title;
        }
        // previews may hold only some toolpaths while drawing: Export works them all out
        let can_export = !self.canvas.doc.ops.is_empty();
        shell::mode_bar(ui, &mut self.shell, self.mode, &title, &self.canvas, can_export, &self.cloud);

        egui::Panel::bottom("status").frame(egui::Frame::new().fill(theme::bg())).show(ui, |ui| {
            // Simulate has its own line there; what just happened (sent, saved, failed) comes first for 8 s
            let now = ui.input(|i| i.time);
            if self.message != self.message_seen.0 {
                self.message_seen = (self.message.clone(), now);
            }
            let fresh = 8.0 - (now - self.message_seen.1);
            let sim = self.simulating() && self.player.ready();
            if sim && fresh > 0.0 {
                ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(fresh + 0.05));
            }
            let message = if sim && fresh <= 0.0 { self.player.info.clone() } else { self.message.clone() };
            shell::status_bar(ui, &mut self.shell, &mut self.canvas, &mut self.cam.prefs.synced, &message, &self.status, has_ops);
        });

        let sel = self.canvas.selection_count();
        if self.left_open {
            egui::Panel::left("rail").resizable(false).exact_size(gcarve_ui::rail::width(if self.shell.rail_wide { 2 } else { 1 })).frame(egui::Frame::new().fill(theme::panel()).inner_margin(gcarve_ui::rail::MARGIN)).show(ui, |ui| {
                let tool = self.canvas.tool;
                let paths = self.canvas.show_paths;
                shell::rail(ui, &mut self.shell, self.mode, tool_id(tool), sel, paths);
            });
        } else {
            egui::Panel::left("rail-folded").resizable(false).exact_size(18.0).frame(egui::Frame::new().fill(theme::panel())).show(ui, |ui| {
                if shell::folded(ui, true, i18n::t("the tool rail"), "") {
                    self.left_open = true;
                }
            });
        }

        // a toolpath form docks at the right, where the side panel was: the drawing narrows instead of being covered
        let dock = self.cam.op.is_some() && ctx.content_rect().width() >= 900.0;
        if dock {
            egui::Panel::right("op-dock").resizable(false).exact_size(560.0).frame(egui::Frame::new().fill(theme::panel())).show(ui, |ui| {
                self.cam.op_dock = Some(ui.max_rect());
                ui.allocate_space(ui.available_size());
            });
        } else if self.right_open {
            egui::Panel::right("inspector").default_size(310.0).size_range(236.0..=640.0).frame(egui::Frame::new().fill(theme::panel())).show(ui, |ui| {
                // The panel keeps the width it has (its edge drags): what it shows is laid out in that width and
                // clipped to it, never pushing the panel wider. Inbox #285: with a vector picked, Properties was
                // wider than the panel, and the panel grew with every frame until it covered the drawing.
                let rect = ui.available_rect_before_wrap();
                let mut body = ui.new_child(egui::UiBuilder::new().max_rect(rect));
                body.set_clip_rect(rect.intersect(ui.clip_rect()));
                inspector::inspector(&mut body, &mut self.shell, &mut self.canvas, self.gen.as_ref());
                ui.allocate_rect(rect, egui::Sense::hover());
            });
        } else {
            egui::Panel::right("inspector-folded").resizable(false).exact_size(18.0).frame(egui::Frame::new().fill(theme::panel())).show(ui, |ui| {
                if shell::folded(ui, false, i18n::t("the side panel"), "⇧⌘P") {
                    self.right_open = true;
                }
            });
        }

        // ---- CAM: simulation playback (SimBar), 2D / 3D view ----
        let simulating = self.simulating();
        if simulating {
            if let Some(g) = &self.gen {
                // new toolpaths: draw one frame with the "Preparing" screen first, then build (it can take a moment)
                if self.player.rev != self.gen_rev && !std::mem::replace(&mut self.sim_wait, true) {
                    ctx.request_repaint();
                } else {
                    self.sim_wait = false;
                    if self.player.rev != self.gen_rev {
                        self.player.front = crate::playback::front_side_paths(&self.canvas.doc); // a back side starts with the front's cuts
                    }
                    self.player.update(&ctx, &self.canvas.doc, g, self.gen_rev, !self.watch_pending); // gen_rev: the paths `g` were built from
                }
            }
            self.player.finish_step(&ctx);
            if self.watch_pending && self.player.ready() {
                self.watch_pending = false;
                self.player.seek(0.0, &ctx);
                self.player.play();
            }
            self.player.tick(&ctx);
        }
        egui::CentralPanel::default().frame(egui::Frame::new()).show(ui, |ui| {
            if self.tabs.len() > 1 {
                let labels = self.tab_labels();
                let mut act = None;
                egui::Panel::top("doctabs").resizable(false).exact_size(30.0).frame(egui::Frame::new().fill(theme::panel())).show(ui, |ui| {
                    act = tabs::strip(ui, &labels, self.cur);
                });
                match act {
                    Some(TabAct::Switch(i)) => self.switch_tab(i),
                    Some(TabAct::Close(i)) => self.close_tab(i),
                    Some(TabAct::New) => self.new_tab(),
                    None => {}
                }
            }
            // the active tool's settings, above the drawing (as in Photoshop)
            if self.mode == Mode::Design && !simulating {
                egui::Panel::top("tool-options").resizable(false).exact_size(36.0).frame(egui::Frame::new().fill(theme::panel()).inner_margin(egui::Margin { left: 10, right: 10, top: 0, bottom: 0 })).show(ui, |ui| {
                    let look = shell::tool_look(tool_id(self.canvas.tool));
                    crate::tools::options_bar(ui, &mut self.canvas, look);
                });
            }
            egui::Panel::bottom("sheets").resizable(false).exact_size(28.0).frame(egui::Frame::new().fill(theme::panel())).show(ui, |ui| {
                shell::sheet_tabs(ui, &mut self.shell, &self.canvas.doc, self.all_sheets);
            });
            egui::CentralPanel::default().frame(egui::Frame::new()).show(ui, |ui| {
                let rect = ui.available_rect_before_wrap();
                self.shell.canvas_rect = rect;
                if !simulating && self.shell.design3d && !self.canvas.doc.reliefs.is_empty() {
                    self.models_3d(ui);
                } else if simulating && self.view_3d {
                    theme::over_canvas(|| self.view3d.ui(ui, &self.player, self.canvas.show_paths));
                    self.puck(ui.ctx(), true);
                    self.status = i18n::t("Drag to turn, scroll to zoom").to_string(); // fits the 230 px slot
                } else {
                    // while simulating, the Show menu decides: all toolpath previews, or the moves cut so far drawn
                    // over the carved board (the tool's trail), or none
                    let show = self.view3d.show;
                    let previews = self.canvas.show_paths;
                    // (nor under the "Preparing" card: a 3D job's lines took longer to draw than a slice of its carving)
                    if simulating && (show.paths != crate::view3d::ShowPaths::All || !self.player.ready()) {
                        self.canvas.show_paths = false;
                    }
                    self.canvas.all_sheets = self.all_sheets && !simulating; // the simulation is of the active sheet
                    self.status = theme::over_canvas(|| self.canvas.ui(ui, self.gen.as_ref(), simulating.then_some(&self.player.view)));
                    self.canvas.show_paths = previews;
                    self.puck(ui.ctx(), false);
                    if simulating && self.player.ready() {
                        if let Some(v) = &self.canvas.view {
                            let painter = ui.painter().with_clip_rect(rect);
                            if show.paths == crate::view3d::ShowPaths::Trail && previews {
                                crate::view3d::draw_moves(&painter, &self.player, show, |x, y, _| v.to_screen(gcarve_core::geom::pt(x, y)));
                            }
                            if show.cutter {
                                let (x, y) = self.player.tool_pos;
                                let c = v.to_screen(gcarve_core::geom::pt(x, y));
                                let r = (self.player.tool_dia as f32 / 2.0 * v.zoom).max(3.0);
                                painter.circle_stroke(c, r, egui::Stroke::new(1.5, egui::Color32::from_rgb(255, 211, 77)));
                                painter.circle_filled(c, 2.0, egui::Color32::from_rgb(255, 211, 77));
                            }
                        }
                    }
                }
                if simulating {
                    self.sim_bar(ui);
                }
                // building the simulation can take a few seconds on a big job: say so, with how far it got
                let busy = if self.sim_wait { Some(0.0) } else { self.player.preparing() };
                if let (true, Some(f)) = (simulating, busy) {
                    busy_card(ui.painter(), rect, i18n::t("Preparing the simulation…"), Some(f));
                }
                self.shell.start_card = self.canvas.doc.shapes.is_empty() && self.canvas.doc.reliefs.is_empty() && !self.canvas.dirty && !simulating && self.cam.prefs.start_card && !self.canvas.card_closed;
                if self.shell.start_card {
                    let recent: Vec<String> = self.recent.iter().take(5).cloned().collect();
                    shell::empty_state(ui, &mut self.shell, rect, &self.canvas.doc, &recent);
                    // Esc closes the card like its ×, unless a dialog or a field has the keyboard
                    if !ctx.egui_wants_keyboard_input() && ctx.memory(|m| m.top_modal_layer().is_none()) && ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
                        self.canvas.card_closed = true;
                    }
                }
            });
        });
        if self.palette.open {
            let posts: Vec<(String, String)> = self.posts.all().into_iter().map(|(p, _)| (p.id, p.name)).collect();
            let vars: Vec<(String, String)> = self.canvas.doc.variables.iter().map(|v| (v.name.clone(), v.expr.clone())).collect();
            let cmds = palette::commands(&posts, &self.canvas.doc.material.post, &vars);
            if let Some(id) = self.palette.ui(&ctx, &cmds, i18n::t("Type a command… e.g. v-carve, nest, board, mach3")) {
                self.shell.push(id);
            }
        }
        self.confirm_ui(&ctx);
        self.recover_ui(&ctx);
        self.about_ui(&ctx);
        self.mcp_ui(&ctx);
        if let Some(cmd) = self.guide.ui(&ctx, dialogs::guide::TOPICS, i18n::t("Search: corners, long board, PDF, order…")) {
            self.shell.push(cmd); // the answer's "Do it" button
        }
        // (a narrow window folds the side panel by itself: that is not the user's choice and is not remembered)
        if (self.left_open, self.right_open) != (self.ui_state.tool_rail, self.ui_state.side_panel) && ctx.content_rect().width() >= 760.0 {
            self.ui_state = UiState { tool_rail: self.left_open, side_panel: self.right_open };
            if !self.shot {
                crate::store::save("ui.json", &serde_json::to_string(&self.ui_state).unwrap_or_default());
            }
        }
        if self.cam.op.is_none() && !(self.canvas.tab_marks.is_empty() && self.canvas.tab_marks_auto.is_empty()) {
            // the tab squares belong to the open Profile form: they stayed on the drawing after it closed
            self.canvas.tab_marks.clear();
            self.canvas.tab_marks_auto.clear();
        }
        let shell = &mut self.shell;
        self.canvas.requests.retain(|r| match r {
            Request::Cmd(id) => {
                shell.push(*id); // context-menu commands
                false
            }
            Request::EditRelief(id) => {
                shell.push(format!("relief:{id}"));
                false
            }
            Request::EditTabs(i) => {
                shell.push(format!("opedit:{i}:tabs"));
                false
            }
            _ => true,
        });
        self.dialogs.ui(&ctx, &mut self.canvas); // text / offset / dogbone / array / align / nest (popups.rs)
        if std::mem::take(&mut self.dialogs.text.want_font) {
            self.files.pick_into(&ctx, i18n::t("Fonts (.ttf, .otf, .zip)"), &["ttf", "otf", "zip"], "font");
        }
        self.cam_ui(&ctx);
        self.export_ui(&ctx);
        self.send_ask_ui(&ctx);
        self.account_ui(&ctx);
        let quiet = self.shot || self.cloud.local();
        // an update was put in place: quit (unsaved work is asked about as usual) so the new version starts
        if gcarve_ui::help::restart_wanted() {
            self.shell.push("quit");
        }
        if let Some(m) = self.help.ui(&ctx, &mut self.cloud, quiet) {
            self.message = m;
        }
        self.cloud_ui(&ctx);
        self.refused_ui(&ctx);
        self.shares_ui(&ctx);
        self.share_project_ui(&ctx);
        self.sync_library(&ctx);
        crate::widgets::focus_ring(&ctx);
        for id in std::mem::take(&mut self.shell.cmds) {
            self.run(&ctx, &id);
        }
        // owner 2026-11-22: say once what is sent, with the switch and the delete / privacy links (the same card in
        // every G app: gcarve_ui::cloud::data_notice); not in screenshots and UI tests
        // … once the Start a job card is gone: both at once stacked one card on the other (UX review 2026-11-27)
        if !self.shot && !crate::store::frozen() && crate::store::load("data-notice-seen").is_none() && self.recover.is_none() && !self.shell.start_card {
            let mut on = gcarve_ui::cloud::reports_on();
            let done = gcarve_ui::cloud::data_notice(&ctx, &mut on, &|s| i18n::t(s));
            if on != gcarve_ui::cloud::reports_on() {
                set_help_improve(on);
            }
            if done {
                crate::store::save("data-notice-seen", "1");
            }
        }
        crate::widgets::select_on_tab(&ctx);
        crate::widgets::focus_in_tree(&ctx);
    }
}

impl App {
    /// Runs the commands whose keys were pressed. The keys are the user's (`gcarve_ui::keymap`, Edit › Keyboard
    /// Shortcuts…); the defaults are the ones written in the menus, the tools' letters and 1 / 2 / 3.
    fn shortcuts(&mut self, ctx: &egui::Context, menu: &crate::shell::MenuInfo, has_ops: bool) {
        use gcarve_ui::keymap::{self, Cmd};
        // the list: once, and while the page is open (names in the language of the moment)
        if !keymap::has_commands() || self.cam.keys_open {
            /// run from anywhere, a text field or a dialog included (the old fixed table); the rest only on the drawing
            const GLOBAL: [&str; 27] = [
                "saveas", "align", "vars", "kind:1", "kind:2", "kind:3", "kind:4", "kind:5", "kind:6", "panels", "watch", "paths", "new", "closetab", "open",
                "save", "jobs", "prefs", "export", "sim", "view3d", "zoom:in", "zoom:out", "zoom:fit", "zoom:board", "zoom:100", "palette",
            ];
            struct Rec(String, Vec<Cmd>);
            impl crate::shell::MenuSink for Rec {
                fn item(&mut self, text: &str, key: &str, _on: bool, id: &str) {
                    // not the clipboard (text fields own those keys), nor rows that name a file, a sheet or an account
                    if !matches!(id, "cut" | "copy" | "paste" | "about" | "quit") && !id.contains(['/', '\\', '.']) && !id.starts_with("recent") {
                        self.1.push(Cmd { id: id.into(), name: text.trim_end_matches('…').into(), group: self.0.clone(), default: key.into(), global: GLOBAL.contains(&id) });
                    }
                }
                fn check(&mut self, text: &str, key: &str, on: bool, _ticked: bool, id: &str) {
                    self.item(text, key, on, id);
                }
                fn sep(&mut self) {}
                fn sub(&mut self, title: &str, _on: bool, add: &mut dyn FnMut(&mut dyn crate::shell::MenuSink)) {
                    let top = std::mem::take(&mut self.0);
                    self.0 = format!("{top} › {title}");
                    add(self);
                    self.0 = top;
                }
            }
            let mut rec = Rec(i18n::t("Tools").into(), Vec::new());
            for (t, name, key) in Tool::ALL {
                rec.1.push(Cmd { id: tool_id(t).into(), name: i18n::t(name).into(), group: rec.0.clone(), default: key.name().into(), global: false });
            }
            for (name, key, id) in [("Design mode", "1", "mode:Design"), ("Toolpaths tab", "2", "tab:toolpaths"), ("Simulate mode", "3", "mode:Simulate")] {
                rec.1.push(Cmd { id: id.into(), name: i18n::t(name).into(), group: i18n::t("View").into(), default: key.into(), global: false });
            }
            crate::shell::menus(
                &mut |title, add| {
                    rec.0 = title.to_string();
                    add(&mut rec);
                },
                &self.canvas,
                menu,
                self.left_open,
                self.right_open,
                has_ops,
            );
            keymap::set_commands(rec.1);
            keymap::set_refused(&["Space"]); // Space + drag pans
        }
        for id in keymap::pressed(ctx) {
            if id == "jobs" && Cloud::web() {
                continue;
            }
            self.shell.push(id);
        }
    }

    /// Web: tell the page about unsaved work, and keep a recovery copy 3 s after the last change (Qt Main.qml recoverTimer).
    fn recover_tick(&mut self, ctx: &egui::Context) {
        if self.shot || self.recover.is_some() {
            return; // the last run's copy waits for its answer: nothing is written over it
        }
        let open = !self.canvas.doc.shapes.is_empty() || !self.canvas.doc.ops.is_empty();
        if open != self.last_open {
            crate::recover::set_open(open);
            self.last_open = open;
        }
        // unsaved work in any tab counts: switching to a saved tab cleared the copy (and the web's leave-page
        // warning) while another tab still had changes. The copy is still of the tab being edited.
        let dirty = self.canvas.dirty || self.tabs.iter().flatten().any(|d| d.canvas.dirty);
        if dirty != self.last_dirty {
            crate::recover::set_dirty(dirty);
            self.last_dirty = dirty;
            if !dirty {
                crate::recover::clear();
                self.recover_at = None;
            }
        }
        let now = ctx.input(|i| i.time);
        // which drawing as well: two opened one after the other can have the same count of changes
        let state = self.canvas.rev ^ (self.doc_id << 40);
        if self.canvas.dirty && state != self.recover_rev {
            self.recover_rev = state;
            // from the first change on, not started again by each one: who never paused for 3 s had no copy at all. A
            // big drawing that takes long to write waits longer (at most a twentieth of the time goes into copies).
            let wait = 3f64.max(20.0 * self.recover_took);
            self.recover_at = self.recover_at.or(Some(now + wait));
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(wait));
        }
        if let Some(at) = self.recover_at {
            if now >= at {
                let start = chrono::Utc::now();
                crate::recover::save(&self.name, &self.safety_copy());
                self.recover_took = (chrono::Utc::now() - start).num_milliseconds().max(0) as f64 / 1000.0;
                self.recover_kept = self.canvas.rev;
                if !crate::recover::kept() && !std::mem::replace(&mut self.no_copy_told, true) {
                    self.message = i18n::t("This drawing is too big to keep a safety copy of: save it yourself now and then").into();
                }
                self.recover_at = None;
            } else {
                // woken a hair early: without this nothing woke it again until the mouse moved, and a crash before that
                // lost the last change
                ctx.request_repaint_after(std::time::Duration::from_secs_f64((at - now).max(0.02)));
            }
        }
    }

    /// What the safety copy holds: this drawing, or (another tab has unsaved work too: it was left out, and a crash took
    /// it) every unsaved one as {"tabs": [[name, project], …]}, this one last.
    fn safety_copy(&self) -> String {
        let one = |c: &Canvas| project::save_project_compact(&c.doc);
        let others: Vec<&DocState> = self.tabs.iter().flatten().filter(|d| d.canvas.dirty).collect();
        if others.is_empty() {
            return one(&self.canvas);
        }
        let mut s = String::from("{\"tabs\":[");
        for (name, c) in others.iter().map(|d| (&d.name, &d.canvas)).chain([(&self.name, &self.canvas)]) {
            s += &format!("[{},{}],", serde_json::to_string(name).unwrap_or_default(), one(c));
        }
        s.pop();
        s + "]}"
    }

    /// The drawings of a safety copy: (name, project).
    fn copied_drawings(name: &str, json: &str) -> Vec<(String, String)> {
        #[derive(Deserialize)]
        struct Tabs<'a> {
            #[serde(borrow)]
            tabs: Vec<(String, &'a serde_json::value::RawValue)>,
        }
        serde_json::from_str::<Tabs>(json).map_or_else(|_| vec![(name.into(), json.into())], |t| t.tabs.into_iter().map(|(n, p)| (n, p.get().into())).collect())
    }

    /// "Restore unsaved work?" at start when a recovery copy exists.
    fn recover_ui(&mut self, ctx: &egui::Context) {
        let Some(r) = &self.recover else { return };
        let mut answer: Option<bool> = None;
        let text = i18n::tf("GCarve kept a copy of \"{name}\" from {time_ms} that was never saved. Restore it?", &[("name", &r.name), ("time_ms", &(crate::recover::when(r.time_ms)))]);
        crate::widgets::Dialog::new(i18n::t("Restore unsaved work?")).show(ctx, |ui| {
            ui.label(text);
            match crate::widgets::buttons(ui, &[(i18n::t("Restore"), true), (i18n::t("Discard"), false)]) {
                Some(0) => answer = Some(true),
                Some(_) => answer = Some(false),
                None if ui.input(|i| i.key_pressed(egui::Key::Enter)) => answer = Some(true),
                None => {} // Esc is no answer: it threw the work away
            }
        });
        let Some(restore) = answer else { return };
        let r = self.recover.take().unwrap();
        if !restore {
            crate::recover::clear();
            return;
        }
        let mut bad = None;
        for (name, json) in Self::copied_drawings(&r.name, &r.json) {
            match project::load_project(&json) {
                Ok(mut d) => {
                    dialogs::relief::rehydrate(&mut d);
                    // a drawing of its own, still unsaved: put into the open tab it kept that one's file, and the
                    // next Save wrote it over another project
                    self.open_copy(d, &name);
                }
                Err(e) => bad = Some(e),
            }
        }
        self.message = i18n::t("Restored your unsaved work").into();
        if let Some(e) = bad {
            self.cloud.report("restore", &e);
            // not thrown away: kept beside the settings for a look by hand, and out of the way of new copies
            crate::store::save("recover-unreadable.json", &r.json);
            self.message = i18n::tf("Could not restore the saved copy: {e}", &[("e", &e)]);
            crate::recover::clear();
        }
        // the old copy stays until the new one is written over it (the drawings are open and unsaved, so one follows)
    }

    /// "Save changes to …?" (Qt discardDialog): Save / Discard / Cancel.
    /// the first tab with unsaved work this quit has not asked about
    fn next_unsaved(&self) -> Option<usize> {
        let asked = |id: u64, rev: u64| self.quit_discard.contains(&(id, rev));
        (0..self.tabs.len()).find(|&i| if i == self.cur { self.canvas.dirty && !asked(self.doc_id, self.canvas.rev) } else { self.tabs[i].as_ref().is_some_and(|d| d.canvas.dirty && !asked(d.id, d.canvas.rev)) })
    }

    /// At the end of the program the safety copy goes, unless it is still needed. A "Restore unsaved work?" nobody
    /// answered yet is asked again next time; and a drawing that was never saved nor given up stays in it (the system can
    /// end the app without the question: a forced log out, a shutdown).
    #[cfg(not(target_arch = "wasm32"))]
    fn keeps_safety_copy(&self) -> bool {
        self.shot || self.recover.is_some() || self.next_unsaved().is_some()
    }

    /// What waits for a pause in the typing goes out now: a bit edited, or a setting changed, less than two seconds
    /// before the quit was lost (the account's older copy came back at the next start). `Cloud::saving` then holds the
    /// quit until it has arrived.
    fn finish_before_quit(&mut self, ctx: &egui::Context) {
        if self.cam.tools.as_mut().is_some_and(|t| t.flush(&mut self.canvas.doc)) {
            self.canvas.touch();
        }
        self.sync_library(ctx);
        if self.prefs_push_at.take().is_some() {
            self.cloud.push_prefs(ctx, serde_json::to_value(&self.cam.prefs.synced).unwrap_or_default());
        }
    }

    fn confirm_ui(&mut self, ctx: &egui::Context) {
        let Some(p) = self.confirm else { return };
        let mut answer: Option<Option<bool>> = None; // Some(Some(save)) / Some(None) = cancel
        crate::widgets::Dialog::new(i18n::t("Unsaved changes")).show(ctx, |ui| {
            ui.label(i18n::tf("Save changes to {name}?", &[("name", &self.name)]));
            match crate::widgets::buttons(ui, &[(i18n::t("Save"), true), (i18n::t("Discard"), false), (i18n::t("Cancel"), false)]) {
                Some(0) => answer = Some(Some(true)),
                Some(1) => answer = Some(Some(false)),
                Some(_) => answer = Some(None),
                None if ui.input(|i| i.key_pressed(egui::Key::Enter)) => answer = Some(Some(true)),
                None if ui.input(|i| i.key_pressed(egui::Key::Escape)) => answer = Some(None),
                None => {}
            }
        });
        match answer {
            Some(Some(save)) => {
                self.confirm = None;
                self.resolve(p, ctx, save);
            }
            Some(None) => {
                self.confirm = None;
                self.quit_discard.clear(); // nothing was thrown away
            }
            None => {}
        }
    }

    /// Help ▸ About GCarve
    /// Help › AI Assistants…: the on / off switch and how to connect; answers waiting MCP requests every frame
    fn mcp_ui(&mut self, ctx: &egui::Context) {
        if crate::mcp::State::start_if_on(&mut self.mcp, ctx, self.shot) {
            // (a menu command that was asked for runs first: the next request means the drawing it leaves)
            while self.shell.cmds.is_empty() {
                let Some(m) = self.mcp.rx.as_ref().and_then(|r| r.try_recv().ok()) else { break };
                if !m.claim.take() {
                    continue; // the assistant was told it wasn't done, and asks again
                }
                let out = crate::mcp::answer(&mut McpHost(self), &m.body);
                let _ = m.reply.send(out);
            }
            if !self.shell.cmds.is_empty() {
                ctx.request_repaint(); // what is still in the queue
            }
        }
        crate::mcp::settings_ui(&mut self.mcp, ctx);
    }

    fn about_ui(&mut self, ctx: &egui::Context) {
        if !self.about_open {
            return;
        }
        let mut open = true;
        crate::widgets::Dialog::new(i18n::t("About GCarve")).open(&mut open).close_footer().width(340.0).show(ctx, |ui| {
            ui.label(RichText::new(i18n::t("GCarve")).font(crate::widgets::bold(20.0)));
            ui.label(crate::i18n::tf("Version {v} · {os}", &[("v", &env!("CARGO_PKG_VERSION")), ("os", &if Cloud::web() { "web" } else { std::env::consts::OS })]));
            ui.add_space(6.0);
            ui.label(i18n::tf("CAM for CNC routers: design, toolpaths, simulation and G-code for {post_library} machine posts.", &[("post_library", &(gcarve_core::postdef::post_library().len()))]));
            ui.add_space(6.0);
            ui.label(RichText::new(i18n::t("Fonts: Liberation Sans (SIL OFL). Single-line fonts: the Hershey Fonts, originally created by Dr. A. V. Hershey at the U. S. National Bureau of Standards; data format by James Hurt, Cognition, Inc.")).small().color(theme::text_dim()));
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if ui.link("gcarve.app").clicked() {
                    self.cloud.open_web(ui.ctx(), "/");
                }
                if ui.link(i18n::t("♥ Donate")).clicked() {
                    self.cloud.open_web(ui.ctx(), "/donate/");
                }
            });
        });
        self.about_open = open;
    }

    /// Toolpaths ▸ Send to / Open GCarve Control (desktop).
    fn control(&mut self, what: &str) {
        match what {
            "send" => {
                self.full_gen();
                match crate::control::prepare(&self.canvas.doc, self.gen.as_ref(), &self.name) {
                    Err(why) => self.message = why,
                    Ok(r) if r.safety.is_empty() => self.message = crate::control::send(&r),
                    Ok(r) => self.send_ask = Some(r),
                }
            }
            _ => crate::control::open(None),
        }
    }

    /// Send to GCarve Control with safety findings asks first, like Export (owner 2026-12-21). Enter does not send.
    fn send_ask_ui(&mut self, ctx: &egui::Context) {
        let Some(r) = self.send_ask.take() else { return };
        let (mut go, mut cancel, mut open) = (false, false, true);
        crate::widgets::Dialog::new(i18n::t("Send to GCarve Control")).id("send-ask").open(&mut open).width(480.0).show(ctx, |ui| {
            safety_list(ui, &r.safety);
            let hit = crate::widgets::buttons(ui, &[(i18n::t("Export anyway"), false), (i18n::t("Cancel"), false)]);
            go = hit == Some(0);
            cancel = hit == Some(1) || ui.input(|i| i.key_pressed(egui::Key::Escape));
        });
        if go {
            self.message = crate::control::send(&r);
        } else if !cancel && open {
            self.send_ask = Some(r);
        }
    }

    // ---- CAM dialogs: every dialog lives in dialogs/*; this hands them the app state they may touch ----
    fn cam_ui(&mut self, ctx: &egui::Context) {
        let mut host = Host {
            canvas: &mut self.canvas,
            files: &self.files,
            message: &mut self.message,
            posts: &mut self.posts,
            templates: &mut self.templates,
            cloud: &mut self.cloud,
            #[cfg(not(target_arch = "wasm32"))]
            jobs: &mut self.jobs,
        };
        self.cam.ui(ctx, &mut host);
        if std::mem::take(&mut self.cam.go_simulate) {
            self.set_mode(Mode::Simulate);
        }
        if let Some(spec) = self.cam.new_sign.take() {
            self.open_target();
            self.message = dialogs::sign::build(&mut self.canvas, &spec);
            self.name = spec.words.lines().next().unwrap_or(i18n::t("Sign")).to_string();
            self.gen_rev = self.canvas.rev.wrapping_sub(1);
            self.shell.push("zoom:board");
        }
        if let Some(spec) = self.cam.new_clock.take() {
            self.open_target();
            self.message = dialogs::clock::build(&mut self.canvas, &spec);
            self.name = i18n::t("Clock").to_string();
            self.gen_rev = self.canvas.rev.wrapping_sub(1);
            self.shell.push("zoom:board");
        }
        if let Some(spec) = self.cam.new_spoil.take() {
            self.open_target();
            self.message = dialogs::spoilboard::build(&mut self.canvas, &spec);
            self.name = i18n::t("Spoilboard").to_string();
            self.gen_rev = self.canvas.rev.wrapping_sub(1);
            self.shell.push("zoom:board");
        }
        if let Some(spec) = self.cam.new_cabinet.take() {
            self.open_target();
            self.message = dialogs::cabinet::build(&mut self.canvas, &spec);
            self.name = i18n::t("Cabinet").to_string();
            self.gen_rev = self.canvas.rev.wrapping_sub(1);
            self.shell.push("zoom:board");
        }
        if let Some(spec) = self.cam.new_cutplan.take() {
            self.open_target();
            self.message = dialogs::cutplan::build(&mut self.canvas, &spec);
            self.name = i18n::t("Cut plan").to_string();
            self.gen_rev = self.canvas.rev.wrapping_sub(1);
            self.shell.push("zoom:board");
        }
        if let Some(spec) = self.cam.new_doors.take() {
            self.open_target();
            self.message = dialogs::doors::build(&mut self.canvas, &spec);
            self.name = i18n::t("Cabinet doors").to_string();
            self.gen_rev = self.canvas.rev.wrapping_sub(1);
            self.shell.push("zoom:board");
        }
        if let Some(spec) = self.cam.new_tray.take() {
            self.open_target();
            self.message = dialogs::tray::build(&mut self.canvas, &spec);
            self.name = if spec.board { i18n::t("Cutting board") } else { i18n::t("Tray") }.to_string();
            self.gen_rev = self.canvas.rev.wrapping_sub(1);
            self.shell.push("zoom:board");
        }
    }

    /// dev (GCARVE_DIALOG=relief-picture + GCARVE_RELIEF_PIC=file): a picture relief, the dialog open on it
    #[cfg(not(target_arch = "wasm32"))]
    fn dev_relief_picture(&mut self, path: &str) {
        let Ok(bytes) = std::fs::read(path) else { return };
        let mut host = Host { canvas: &mut self.canvas, files: &self.files, message: &mut self.message, posts: &mut self.posts, templates: &mut self.templates, cloud: &mut self.cloud, jobs: &mut self.jobs };
        dialogs::relief::import_picture(path, &bytes, &mut host);
        self.cam.relief = Some(dialogs::relief::ReliefDialog::default());
    }

    fn import_stl(&mut self, name: &str, bytes: &[u8]) {
        let mut host = Host {
            canvas: &mut self.canvas,
            files: &self.files,
            message: &mut self.message,
            posts: &mut self.posts,
            templates: &mut self.templates,
            cloud: &mut self.cloud,
            #[cfg(not(target_arch = "wasm32"))]
            jobs: &mut self.jobs,
        };
        dialogs::relief::import_file(name, bytes, &mut host);
        self.cam.relief = Some(dialogs::relief::ReliefDialog::default());
    }

    /// Playback bar over the canvas (Qt SimBar.qml): play/pause, scrubber, speed, machine time, 2D/3D.
    fn sim_bar(&mut self, ui: &mut egui::Ui) {
        let rect = ui.max_rect();
        let bar = egui::Rect::from_min_max(egui::pos2(rect.left() + 12.0, rect.bottom() - 48.0), egui::pos2(rect.right() - 12.0, rect.bottom() - 8.0));
        let ctx = ui.ctx().clone();
        ui.scope_builder(egui::UiBuilder::new().max_rect(bar), |ui| {
            egui::Frame::new().fill(theme::panel()).stroke(egui::Stroke::new(1.0, theme::border())).corner_radius(6).inner_margin(egui::Margin::symmetric(8, 6)).show(ui, |ui| {
                ui.set_width(bar.width() - 16.0);
                // SimBar.qml: flat ▶/❚❚ and ⏮, scrubber, mono time, speed, Finish, 3D, hide
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    use crate::widgets::Button as B;
                    let ready = self.player.ready();
                    let playing = self.player.playing;
                    let r = ui.add_enabled(ready, B::new(if playing { "" } else { "▶" }).flat().min_width(36.0)).tip(if playing { i18n::t("Pause") } else { i18n::t("Watch the cut (restart when finished)") });
                    if playing {
                        for dx in [-3.0, 3.0] {
                            ui.painter().rect_filled(egui::Rect::from_center_size(r.rect.center() + egui::vec2(dx, 0.0), egui::vec2(3.0, 11.0)), 1.0, theme::text());
                        }
                    }
                    if r.clicked() {
                        self.player.toggle();
                    }
                    if ui.add_enabled(ready, B::new("⏮").flat().min_width(32.0)).tip(i18n::t("Back to the start")).clicked() {
                        self.player.pause();
                        self.player.seek(0.0, &ctx);
                    }
                    let mut p = self.player.progress();
                    // phones: no time or speed in the bar (play, scrub, Finish, 3D, Show fit)
                    let phone = ctx.content_rect().width() < 600.0;
                    let w = (ui.available_width() - if phone { 290.0 } else { 500.0 }).max(40.0); // room for the Show menu
                    ui.spacing_mut().slider_width = w;
                    if ui.add_enabled(ready, egui::Slider::new(&mut p, 0.0..=1.0).show_value(false).handle_shape(egui::style::HandleShape::Circle)).tip(i18n::t("Drag to scrub through the job (rewinding re-cuts from the start)")).changed() {
                        self.player.pause();
                        self.player.seek(p, &ctx);
                    }
                    if !phone {
                        ui.label(RichText::new(self.player.time_text()).font(egui::FontId::monospace(12.0)));
                        // any speed from real time to 200× (Finish = instant); faster would only stamp more moves per frame
                        ui.spacing_mut().slider_width = 80.0;
                        let mut sp = self.player.speed.clamp(1.0, MAX_SIM_SPEED);
                        if ui.add(egui::Slider::new(&mut sp, 1.0..=MAX_SIM_SPEED).logarithmic(true).handle_shape(egui::style::HandleShape::Circle).suffix("×").fixed_decimals(0)).tip(i18n::t("Playback speed: 1× is the machine's real speed")).changed() {
                            self.player.speed = sp;
                        }
                    }
                    if ui.add_enabled(ready, B::new(i18n::t("Finish")).flat()).tip(i18n::t("Jump to the finished part")).clicked() {
                        self.player.pause();
                        self.player.seek(1.0, &ctx);
                    }
                    if ui.add(B::new(if self.view_3d { "2D" } else { "3D" }).flat().min_width(52.0)).tip(if self.view_3d { i18n::t("Back to the drawing view") } else { i18n::t("Rotate the carved board in 3D (⌘3)") }).clicked() {
                        self.view_3d = !self.view_3d;
                    }
                    self.show_menu(ui);
                    if crate::icons::IconButton::new("remove").size(14.0).padding(3.0).tip(i18n::t("Hide the simulation")).show(ui).clicked() {
                        self.shell.push("showsim");
                    }
                });
            });
        });
    }

    /// Simulate bar › Show: toolpaths (all / cut so far / hidden), rapid moves, cutter; same in 2D and 3D, remembered.
    fn show_menu(&mut self, ui: &mut egui::Ui) {
        use crate::view3d::ShowPaths;
        let before = self.view3d.show;
        let s = &mut self.view3d.show;
        ui.menu_button(i18n::t("Show ▾"), |ui| {
            ui.label(RichText::new(i18n::t("Toolpaths")).color(theme::text_dim()));
            ui.radio_value(&mut s.paths, ShowPaths::All, i18n::t("All moves"));
            ui.radio_value(&mut s.paths, ShowPaths::Trail, i18n::t("Cut so far (tool trail)"));
            ui.radio_value(&mut s.paths, ShowPaths::Hidden, i18n::t("Hidden"));
            ui.separator();
            crate::widgets::checkbox(ui, &mut s.rapids, i18n::t("Rapid moves (red)"));
            crate::widgets::checkbox(ui, &mut s.cutter, i18n::t("Cutter"));
            ui.separator();
            let mut lit = self.player.backlit;
            if crate::widgets::checkbox(ui, &mut lit, i18n::t("Lithophane (lit from behind, 2D)")).on_hover_text(i18n::t("Thin wood glows, thick wood stays dark: how a lithophane looks against a window")).changed() {
                self.player.set_backlit(lit);
            }
            if !self.canvas.show_paths {
                ui.label(RichText::new(i18n::t("The status bar's Paths switch is off: toolpaths stay hidden")).color(theme::text_dim()).size(11.0));
            }
        })
        .response
        .on_hover_text(i18n::t("What the simulation draws over the board: toolpaths, the tool's trail, rapid moves, the cutter"));
        if self.view3d.show != before {
            self.view3d.show.save();
        }
    }

    /// The export files for the current state, without the toolpaths switched off in the list
    #[cfg(any(test, target_arch = "wasm32"))] // the web's smoke test and the UI tests
    fn export_files(&self, raise: f64, tiling: Option<pipeline::Tiling>) -> Option<pipeline::ExportResult> {
        self.export_files_with(raise, tiling, false, &pipeline::Pick::shown(&self.canvas.doc), &self.name)
    }

    /// The export window's files as it is set now
    fn export_dlg_files(&self, d: &ExportDlg, ghost: bool) -> Option<pipeline::ExportResult> {
        let raise = if ghost { 0.0 } else { self.export_raise(d) };
        self.export_files_with(raise, self.export_tiling(d), ghost, &d.pick, &self.export_name(d))
    }

    /// What the files' names start with. A part of the job says which part: exported one after the other, "01_<bit>"
    /// of the second toolpath would write over the first one's.
    fn export_name(&self, d: &ExportDlg) -> String {
        self.part_name(&d.pick, &d.group)
    }
    fn part_name(&self, pick: &pipeline::Pick, group: &Option<String>) -> String {
        let ops = &self.canvas.doc.ops;
        let picked: Vec<&str> = ops.iter().enumerate().filter(|(i, _)| pick.has(*i)).map(|(_, o)| o.name.as_str()).collect();
        let part = match (group, picked.as_slice()) {
            (_, p) if p.len() == ops.len() => return self.name.clone(),
            (Some(g), _) if !g.is_empty() && ops.iter().enumerate().all(|(i, o)| pick.has(i) == (o.op_group == *g)) => g.clone(),
            // (one file per toolpath: each file's own name says it)
            _ if pick.each => return self.name.clone(),
            (_, []) => return self.name.clone(),
            (_, [one]) => one.to_string(),
            (_, [first, rest @ ..]) => format!("{first}-and-{}-more", rest.len()),
        };
        format!("{}_{}", self.name, part.replace(|c: char| !c.is_alphanumeric() && c != '-' && c != '_', "-"))
    }

    /// `ghost`: the raised, spindle-off twin of every file (`_GHOST`)
    fn export_files_with(&self, raise: f64, tiling: Option<pipeline::Tiling>, ghost: bool, pick: &pipeline::Pick, name: &str) -> Option<pipeline::ExportResult> {
        let gen = self.gen.as_ref()?;
        let ts = chrono::Local::now().format("%I:%M %p, %A %B %-d %Y").to_string();
        let post = pipeline::active_post(&self.canvas.doc, &|id| self.posts.find(id));
        let mut r = pipeline::export_picked(&self.canvas.doc, gen, name, &ts, raise, &post, tiling, ghost, pick);
        r.safety.splice(0..0, self.post_missing());
        Some(r)
    }

    /// The drawing's G-code style isn't here, and another one stands in for it
    fn post_missing(&self) -> Option<String> {
        let post = pipeline::active_post(&self.canvas.doc, &|id| self.posts.find(id));
        pipeline::post_missing(&self.canvas.doc, &post).map(|(name, post)| i18n::tf("This drawing's G-code style “{name}” is not on this computer. The files would be written as {post}: choose the style for your machine first.", &[("name", &name), ("post", &post)]))
    }

    fn export_tiling(&self, d: &ExportDlg) -> Option<pipeline::Tiling> {
        let doc = &self.canvas.doc;
        d.tile.then(|| pipeline::Tiling { along_x: !d.tile_y, len: units::get(doc, &d.tile_len, true).unwrap_or(0.0), overlap: units::get(doc, &d.tile_overlap, true).unwrap_or(0.0).max(0.0) })
    }

    /// The setup sheet for an export with these settings (File ▸ Setup Sheet…, the Export dialog's box).
    /// File › Setup Sheet…: what the export window would write now, under the same file names
    fn shown_setup_sheet(&self) -> Option<String> {
        let pick = pipeline::Pick::shown(&self.canvas.doc);
        self.setup_sheet(0.0, &[], &pick, &self.part_name(&pick, &None))
    }

    fn setup_sheet(&self, raise: f64, names: &[String], pick: &pipeline::Pick, name: &str) -> Option<String> {
        let gen = self.gen.as_ref()?;
        let post = pipeline::active_post(&self.canvas.doc, &|id| self.posts.find(id));
        Some(crate::setupsheet::html(&self.canvas.doc, gen, name, raise, &post, names, pick))
    }

    /// Every export opens the Export dialog (Qt ExportGuard.qml): file names, folder, air-cut height, safety check.
    /// `keep`: the toolpaths ticked at the start, `group`: the folder whose Export button it was.
    fn start_export(&mut self, air_cut: bool, keep: Vec<bool>, group: Option<String>) {
        let raise = if air_cut { pipeline::air_cut_raise(&self.canvas.doc) } else { 0.0 };
        self.full_gen(); // (also when it opens anew because an assistant added a toolpath)
        if let Some(g) = self.gen.as_ref().filter(|g| !g.warnings.is_empty()) {
            self.message = format!("⚠ {}", g.warnings.iter().map(|w| i18n::msg(w)).collect::<Vec<_>>().join(" · "));
        }
        #[cfg(not(target_arch = "wasm32"))]
        let folder = self.project_path.as_ref().and_then(|p| self.jobs.job_for(p)).map(|j| j.join("gcode")).or_else(|| crate::store::load(EXPORT_FOLDER_KEY).map(PathBuf::from).filter(|p| p.is_dir()));
        let mut d = ExportDlg {
            air: air_cut,
            pick: pipeline::Pick { keep, each: crate::store::load("export-each").as_deref() == Some("1"), max_minutes: 0.0 },
            group,
            raise: units::text(&self.canvas.doc, raise),
            names: Vec::new(),
            plan: Vec::new(),
            issues: Vec::new(),
            rev: self.canvas.rev,
            listed: self.canvas.doc.ops.clone(),
            // the boxes keep their last setting (ticket #269); Tile changes the cuts, so it starts off each time
            sheet: crate::store::load("export-sheet").as_deref() != Some("0"),
            zip: crate::store::load("export-zip").as_deref() != Some("0"),
            split: cfg!(feature = "split") && crate::store::load("export-split").as_deref() == Some("1"),
            split_h: crate::store::load("export-split-hours").unwrap_or_else(|| "4".into()),
            tile: false,
            tile_y: self.canvas.doc.material.h > self.canvas.doc.material.w,
            tile_len: units::text(&self.canvas.doc, 24.0),
            tile_overlap: units::text(&self.canvas.doc, 1.0),
            ghost: !air_cut && crate::store::load("export-ghost").as_deref() == Some("1"),
            post: self.canvas.doc.material.post.clone(),
            #[cfg(not(target_arch = "wasm32"))]
            folder,
        };
        self.export_replan(&mut d);
        self.export = Some(d);
    }

    /// File names, plan and safety list for the export window as it is set now
    fn export_replan(&self, d: &mut ExportDlg) {
        d.pick.max_minutes = if d.split { split_hours(&d.split_h).map_or(d.pick.max_minutes, |h| h * 60.0) } else { 0.0 };
        if let Some(r) = self.export_dlg_files(d, false) {
            d.names = r.files.iter().map(|f| f.filename.clone()).collect(); // Qt refreshPlan: names follow the new plan
            d.plan = r.plan;
            d.issues = r.safety;
        }
    }

    fn export_ui(&mut self, ctx: &egui::Context) {
        let Some(mut d) = self.export.take() else { return };
        let (mut ok, mut cancel, mut replan, mut choose_post) = (false, false, false, false);
        // the drawing changed under the window (an assistant): what is written must be what the safety list was made from,
        // and seen before Export counts
        let changed = d.rev != self.canvas.rev;
        if changed {
            d.rev = self.canvas.rev;
            self.full_gen();
            d.pick.keep = follow_ticks(&d.listed, &d.pick.keep, &self.canvas.doc.ops, d.group.is_some());
            d.listed = self.canvas.doc.ops.clone();
            self.export_replan(&mut d);
        }
        #[cfg(not(target_arch = "wasm32"))]
        let mut pick = false;
        if d.post != self.canvas.doc.material.post {
            d.post = self.canvas.doc.material.post.clone();
            replan = true;
        }
        let post_name = self.posts.all().into_iter().find(|(p, _)| p.id == d.post).map_or_else(|| i18n::tf("“{name}” is not on this computer", &[("name", &d.post)]), |(p, _)| p.name);
        let title = if d.air { i18n::t("Export Air-Cut Test") } else { i18n::t("Export G-code") };
        let mut open = true;
        crate::widgets::Dialog::new(title).id("export").steady_top().open(&mut open).width(580.0).show(ctx, |ui| {
            ui.spacing_mut().item_spacing.y = 10.0;
            let dim = |t: String| RichText::new(t).size(11.0).color(theme::text_dim());
            if d.air {
                ui.add(egui::Label::new(i18n::t("Writes the job with every Z raised so the machine runs the whole program in the air. Zero Z on the material as usual. Files end in _AIRCUT and say AIR CUT TEST in the header.")).wrap());
                ui.horizontal(|ui| {
                    ui.label(crate::i18n::tf("Raise Z by ({unit})", &[("unit", &units::name(&self.canvas.doc))]));
                    replan = units::num_field(ui, "raise", &mut d.raise, &self.canvas.doc, true, 110.0).is_some();
                });
            }
            let sheets = &self.canvas.doc.sheets;
            let same = sheets.iter().all(|m| m.table_shift() == sheets[0].table_shift());
            for (j, at) in sheets.iter().enumerate().filter_map(|(j, m)| Some((j, m.table_shift()?))).take(if same { 1 } else { 6 }) {
                let who = if !same { format!("{}: ", shell::sheet_name(&self.canvas.doc, j)) } else { String::new() };
                ui.add(egui::Label::new(RichText::new(who + &shell::table_zero(&self.canvas.doc, at)).color(theme::text_strong())).wrap());
            }
            if self.canvas.doc.ops.len() > 1 {
                replan |= export_ticks(ui, &self.canvas.doc, &mut d.pick);
            }
            // (not offered yet: it has to run on a real machine first, `cargo … --features split`)
            if cfg!(feature = "split") {
              ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                if crate::widgets::checkbox(ui, &mut d.split, i18n::t("Split long files")).tip(i18n::t("For jobs of many hours: each part is a file of its own that starts and ends with the bit up, so the machine can rest or be switched off in between. Never inside a move. The times are estimates.")).changed() {
                    crate::store::save("export-split", if d.split { "1" } else { "0" });
                    replan = true;
                }
                if d.split {
                    ui.label(i18n::t("at most"));
                    if crate::widgets::number_field(ui, &mut d.split_h, 60.0, "", |t| split_hours(t).is_some()).changed() && split_hours(&d.split_h).is_some() {
                        crate::store::save("export-split-hours", d.split_h.trim());
                        replan = true;
                    }
                    ui.label(i18n::t("hours each"));
                }
              });
            }
            if d.split {
                ui.label(RichText::new(i18n::t("New: not yet tried on a real machine. Watch the start of every part, with a hand on the stop button.")).size(12.0).color(theme::warning()));
            }
            let head = if d.names.is_empty() { i18n::t("No file: tick a toolpath").to_string() } else if d.names.len() == 1 { i18n::t("File").to_string() } else { i18n::tf("{n} files, in cutting order (change the names if you like)", &[("n", &d.names.len())]) };
            ui.label(RichText::new(head).size(11.0).font(crate::widgets::bold(11.0)).color(theme::text_dim()));
            // many files (several bits × sheets × tiles): the list scrolls, the buttons stay in view
            // (as tall as it can get from the start: with every tick that added a file the window grew and moved)
            let several = self.canvas.doc.ops.len() > 1;
            let tall = if several { (52.0 * (self.canvas.doc.ops.len() * self.canvas.doc.sheets.len().max(1)) as f32).min((ctx.content_rect().height() - 790.0).clamp(110.0, 250.0)) } else { 250.0 };
            egui::ScrollArea::vertical().id_salt("export-files").max_height(tall).auto_shrink([true, !several]).show(ui, |ui| {
                for (i, n) in d.names.iter_mut().enumerate() {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    ui.add(crate::widgets::field(n).id(egui::Id::new(("export-name", i))).desired_width(560.0));
                    ui.spacing_mut().item_spacing.y = 10.0;
                    if let Some((tool, paths)) = d.plan.get(i) {
                        ui.add(egui::Label::new(dim(if paths.is_empty() { tool.clone() } else { format!("{tool}  ·  {paths}") })).truncate());
                    }
                }
            });
            // the post, where VCarve users look for it: in the save dialog (UX review 2026-11-27)
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                ui.label(i18n::t("G-code style")).on_hover_text(i18n::t("Post-processor: the dialect your controller reads (WinCNC, GRBL, Mach3…)"));
                ui.label(RichText::new(&post_name).font(crate::widgets::bold(theme::FONT_SIZE)));
                choose_post = ui.add(crate::widgets::Button::new(i18n::t("Choose…")).min_width(84.0)).clicked();
            });
            #[cfg(not(target_arch = "wasm32"))]
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                ui.label(i18n::t("Save to"));
                let (text, col) = match &d.folder {
                    Some(f) => (f.display().to_string(), theme::text()),
                    None => (i18n::t("Choose a folder…").to_string(), theme::warning()),
                };
                ui.allocate_ui(egui::vec2(580.0 - 60.0 - 90.0, 20.0), |ui| ui.add(egui::Label::new(RichText::new(text).color(col)).truncate()));
                ui.add_space((580.0 - ui.min_rect().width() - 84.0).max(0.0));
                pick |= ui.add(crate::widgets::Button::new(i18n::t("Choose…")).min_width(84.0)).clicked();
            });
            #[cfg(target_arch = "wasm32")]
            if d.names.len() + usize::from(d.sheet) > 1 {
                if crate::widgets::checkbox(ui, &mut d.zip, i18n::t("Download everything as one .zip file")).changed() {
                    crate::store::save("export-zip", if d.zip { "1" } else { "0" });
                }
            } else {
                ui.add(egui::Label::new(RichText::new(i18n::t("The file downloads to your browser's Downloads folder.")).size(12.0).color(theme::text_dim())).wrap());
            }
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                replan |= crate::widgets::checkbox(ui, &mut d.tile, i18n::t("Tile (long board)")).tip(i18n::t("Cuts the job in sections. Each tile's files start at zero: cut tile 1, slide the board by the tile length minus the overlap, cut tile 2, and so on. XY zero must be the bottom-left corner.")).changed();
                if d.tile {
                    let doc = &self.canvas.doc;
                    ui.label(i18n::tf("every ({unit})", &[("unit", &units::name(doc))]));
                    replan |= units::num_field(ui, "tile-len", &mut d.tile_len, doc, true, 96.0).is_some();
                    ui.label(i18n::t("overlap"));
                    replan |= units::num_field(ui, "tile-ov", &mut d.tile_overlap, doc, true, 90.0).is_some();
                    replan |= crate::widgets::combo_box("tile-axis").selected_text(if d.tile_y { i18n::t("along Y") } else { i18n::t("along X") }).width(84.0).show_ui(ui, |ui| ui.selectable_value(&mut d.tile_y, false, i18n::t("along X")).changed() | ui.selectable_value(&mut d.tile_y, true, i18n::t("along Y")).changed()).inner.unwrap_or(false);
                }
            });
            if crate::widgets::checkbox(ui, &mut d.sheet, i18n::t("Setup sheet for the operator")).tip(i18n::tf("{name}_setup.html: a printable page per sheet with the bits, depths and zero", &[("name", &self.export_name(&d))])).changed() {
                crate::store::save("export-sheet", if d.sheet { "1" } else { "0" });
            }
            if !d.air && crate::widgets::checkbox(ui, &mut d.ghost, i18n::t("Ghost run of each file too")).tip(i18n::tf("A _GHOST copy of each file: spindle off, bit {material} above the board, to watch the moves first", &[("material", &(units::text(&self.canvas.doc, pipeline::air_cut_raise(&self.canvas.doc))))])).changed() {
                crate::store::save("export-ghost", if d.ghost { "1" } else { "0" });
            }
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(i18n::t("Simulate and air-cut new jobs first. No warranty;")).small().color(theme::text_dim()));
                ui.hyperlink_to(RichText::new(i18n::t("terms")).small(), "https://gcarve.app/terms/#gcode");
            });
            if self.canvas.doc.material.machine.is_none() && self.canvas.doc.material.auto_feeds {
                dialogs::no_machine_note(ui); // same as the toolpath dialogs
            }
            if !d.issues.is_empty() {
                safety_list(ui, &d.issues);
            }
            let go = if !d.issues.is_empty() { i18n::t("Export anyway") } else if cfg!(target_arch = "wasm32") { i18n::t("Download") } else { i18n::t("Export") };
            #[cfg(not(target_arch = "wasm32"))]
            let can = d.folder.is_some() && !d.names.is_empty();
            #[cfg(target_arch = "wasm32")]
            let can = !d.names.is_empty();
            ui.spacing_mut().item_spacing.y = 6.0;
            // (the shared row: it sticks to the bottom of a small window, where these two were below the edge)
            match crate::widgets::buttons(ui, &[(i18n::t("Cancel"), false), (go, d.issues.is_empty() && can)]) {
                Some(0) => cancel = true,
                Some(_) if can => ok = true,
                Some(_) if d.names.is_empty() => {}
                #[cfg(not(target_arch = "wasm32"))]
                Some(_) => pick = true, // no folder yet: ask for it
                _ => {}
            }
            ok |= can && ui.input(|i| i.key_pressed(egui::Key::Enter)) && ctx.memory(|m| m.focused().is_none());
            // a raise or tile size that can't be read must never become a file (an air cut raised 0.001 in)
            if let Some(bad) = crate::widgets::unreadable(ui) {
                crate::widgets::unreadable_note(ui, &bad);
                ok = false;
            }
        });
        if choose_post {
            self.shell.push("posts");
        }
        #[cfg(not(target_arch = "wasm32"))]
        if pick && !gcarve_ui::store::frozen() {
            let mut ask = rfd::FileDialog::new().set_title(i18n::t("Export G-code to folder"));
            if let Some(f) = &d.folder {
                ask = ask.set_directory(f);
            }
            if let Some(f) = ask.pick_folder() {
                d.folder = Some(f);
            }
        }
        if replan {
            self.export_replan(&mut d);
        }
        ok &= !changed;
        if ok {
            if let Some(r) = self.export_dlg_files(&d, false) {
                if !self.shell.tour.exported {
                    self.shell.tour.exported = true;
                    self.shell.tour.save();
                }
                if !self.staff {
                    self.cloud.event_detail("export", &format!("{} file(s), {}", r.files.len(), self.canvas.doc.material.post));
                }
                different_names(&mut d.names, &r.files.iter().map(|f| f.filename.as_str()).collect::<Vec<_>>());
                let mut files: Vec<(String, Vec<u8>)> = r.files.into_iter().enumerate().map(|(i, f)| (pipeline::clean_file_name(d.names.get(i).map(String::as_str).unwrap_or(""), &f.filename), f.text.into_bytes())).collect();
                if d.ghost && !d.air {
                    // the ghost twins, named after the real files: "<name>_GHOST.<ext>"
                    if let Some(g) = self.export_dlg_files(&d, true) {
                        let twin = |real: &str| real.rsplit_once('.').map_or(format!("{real}_GHOST"), |(stem, ext)| format!("{stem}_GHOST.{ext}"));
                        let named: Vec<(String, Vec<u8>)> = g.files.into_iter().enumerate().map(|(i, f)| (files.get(i).map_or(f.filename.clone(), |(n, _)| twin(n)), f.text.into_bytes())).collect();
                        files.extend(named);
                    }
                }
                if d.sheet {
                    // the sheet describes the toolpaths in these files (its own file names when the export is tiled)
                    let name = self.export_name(&d);
                    if let Some(html) = self.setup_sheet(self.export_raise(&d), if d.tile { &[] } else { &d.names }, &d.pick, &name) {
                        files.push((pipeline::clean_file_name(&format!("{name}_setup.html"), ""), html.into_bytes()));
                    }
                }
                #[cfg(not(target_arch = "wasm32"))]
                if let Some(dir) = &d.folder {
                    // into the project's own job folder, every toolpath, as it is: older files don't stay among the new
                    let (job, stem) = (self.project_path.as_ref().and_then(|p| self.jobs.job_for(p)).filter(|j| j.join("gcode") == *dir), self.project_path.as_ref().and_then(|p| Some(p.file_stem()?.to_string_lossy().into_owned())));
                    let written: Vec<String> = files.iter().map(|f| f.0.clone()).collect();
                    let all = !d.air && !d.tile && d.group.is_none() && d.pick.keep.iter().all(|k| *k);
                    if self.write_export(dir, files) {
                        if let (Some(_), Some(stem), false) = (job, stem, d.air) {
                            let said = crate::jobs::older_files(dir, &stem, &written, all).unwrap_or_else(|e| format!(". {e}"));
                            self.message += &said;
                            self.jobs.refresh();
                        }
                    }
                }
                #[cfg(target_arch = "wasm32")]
                {
                    // several files: one .zip download instead of a browser prompt per file
                    let files = if d.zip && files.len() > 1 { vec![(format!("{}_gcode.zip", self.name), files::zip(&files))] } else { files };
                    files::save_many(files, self.files.msg_tx.clone());
                }
            }
        } else if !cancel && open {
            self.export = Some(d);
        }
    }

    fn export_raise(&self, d: &ExportDlg) -> f64 {
        // an unreadable or empty box = the usual air-cut height, never "next to nothing"
        if d.air { units::get(&self.canvas.doc, &d.raise, true).ok().filter(|v| *v > 0.0).unwrap_or_else(|| pipeline::air_cut_raise(&self.canvas.doc)) } else { 0.0 }
    }

    /// Writes the files into `dir`; earlier versions move to `history/` (Qt archiveRevision on every export).
    #[cfg(not(target_arch = "wasm32"))]
    fn write_export(&mut self, dir: &std::path::Path, files: Vec<(String, Vec<u8>)>) -> bool {
        let mut names = Vec::new();
        for (n, b) in &files {
            let p = dir.join(n);
            let rev = match crate::jobs::archive_revision(&p, &String::from_utf8_lossy(b)) {
                Ok(r) => r,
                Err(e) => {
                    self.message = e;
                    return false;
                }
            };
            // whole or not at all: a file cut short by a full disk has no spindle-off and no lift at its end
            if let Err(e) = std::fs::create_dir_all(dir).and_then(|_| gcarve_ui::store::write_file(&p, b)) {
                self.message = i18n::tf("Cannot write {p}: {e}", &[("p", &(p.display())), ("e", &e)]);
                return false;
            }
            names.push(if rev > 1 { format!("{n} (r{rev})") } else { n.clone() });
        }
        crate::store::save(EXPORT_FOLDER_KEY, &dir.to_string_lossy());
        self.jobs.refresh();
        self.message = crate::i18n::tf("Exported {names} to {dir}", &[("names", &names.join(", ")), ("dir", &dir.display())]);
        true
    }
}

impl App {
    /// the open document is about to be sent to the cloud (`id` empty = as a new project)
    fn cloud_sent(&mut self, id: &str, name: &str) {
        if self.cloud.busy == 0 {
            self.cloud_saving.clear(); // left by saves that failed
        }
        self.cloud_saving.retain(|s| s.id.is_empty() || s.id != id);
        self.cloud_saving.push(CloudSave { id: id.into(), name: name.into(), doc: self.doc_id, rev: self.canvas.rev, again: false });
    }

    /// a cloud save was answered, `at` = the version it is now. True = Save was pressed again meanwhile.
    fn cloud_landed(&mut self, ctx: &egui::Context, id: &str, name: &str, at_rev: i64) -> bool {
        // (two saves can be on their way: the one with this id, else the new project of this name)
        let at = self.cloud_saving.iter().position(|s| s.id == id).or_else(|| self.cloud_saving.iter().position(|s| s.id.is_empty() && s.name == name)).or_else(|| self.cloud_saving.iter().position(|s| s.id.is_empty()));
        let (doc, rev, again) = at.map(|i| self.cloud_saving.remove(i)).map_or((0, 0, false), |s| (s.doc, s.rev, s.again));
        if doc == self.doc_id {
            self.cloud_id = id.into();
            self.cloud_rev = at_rev;
            self.name = name.into();
            self.canvas.dirty &= self.canvas.rev != rev; // edits made while it uploaded stay unsaved
        } else if let Some(d) = self.tabs.iter_mut().flatten().find(|d| d.id == doc) {
            d.cloud_id = id.into();
            d.cloud_rev = at_rev;
            d.name = name.into();
            d.canvas.dirty &= d.canvas.rev != rev;
            if again && d.canvas.dirty {
                // Save was pressed twice, then another tab picked: the second one goes out from where it is
                let (json, rev) = (project::save_project(&d.canvas.doc), d.canvas.rev);
                self.cloud_saving.push(CloudSave { id: id.into(), name: name.into(), doc, rev, again: false });
                self.cloud.save_version(ctx, id, name, None, &json, at_rev, false);
            }
        }
        again && doc == self.doc_id && self.canvas.dirty
    }

    /// a cloud save was refused: a newer version is there. Nothing was written; ask.
    fn cloud_refused(&mut self, id: &str, rev: i64, updated: i64, gone: bool) {
        let Some(i) = self.cloud_saving.iter().position(|s| s.id == id) else { return };
        let s = self.cloud_saving.remove(i);
        let base = if s.doc == self.doc_id { self.cloud_rev } else { self.tabs.iter().flatten().find(|d| d.id == s.doc).map_or(0, |d| d.cloud_rev) };
        self.message = i18n::t("Not saved yet: the project was changed somewhere else").into();
        if self.tab_index(s.doc).is_none() {
            return; // closed, or a copy by now (`moves_to`): nothing left to ask about
        }
        self.refused.retain(|r| r.doc != s.doc);
        self.refused.push(Refused { doc: s.doc, base, c: gcarve_ui::conflict::Conflict { id: id.into(), name: s.name, rev, updated, gone } });
    }

    fn refused_ui(&mut self, ctx: &egui::Context) {
        use gcarve_ui::conflict::{ask, copy_name, Choice};
        // one after the other: the answers name the project only, and two "Replace it" at once marked the refused one saved
        if self.cloud.busy > 0 && !self.cloud_saving.is_empty() {
            return;
        }
        let Some(choice) = self.refused.first().and_then(|r| ask(ctx, &r.c)) else { return };
        let Refused { doc, base, c } = self.refused.remove(0);
        let Some(i) = self.tab_index(doc) else { return };
        if choice != Choice::NotNow {
            self.switch_tab(i);
        }
        let json = || project::save_project(&self.canvas.doc);
        match choice {
            Choice::KeepBoth => {
                let j = json();
                let folder = self.cloud.projects.iter().find(|p| p.id == c.id).map_or(String::new(), |p| p.folder.clone());
                let name = if c.gone { c.name } else { copy_name(&c.name, &self.cloud.projects) };
                self.cloud_sent("", &name);
                if c.gone {
                    self.cloud.save_version(ctx, "", &name, Some(&folder), &j, 0, false);
                } else {
                    self.cloud.save_copy(ctx, &c.id, base, &name, &folder, &j);
                }
            }
            Choice::Replace => {
                let j = json();
                self.cloud_sent(&c.id, &c.name);
                self.cloud.save_version(ctx, &c.id, &c.name, None, &j, c.rev, true);
            }
            Choice::UseStored => {
                self.reopen = Some(doc);
                self.cloud.open_version(ctx, &c.id);
            }
            Choice::NotNow => {}
        }
    }

    /// a new version is being put in place
    fn updating(&self) -> bool {
        #[cfg(not(target_arch = "wasm32"))]
        return gcarve_ui::help::installing();
        #[cfg(target_arch = "wasm32")]
        false
    }

    fn save_to_cloud(&mut self, ctx: &egui::Context) {
        if !self.cloud.signed_in() {
            self.account.reason = i18n::t("Sign in (free) to save this drawing to your account. To keep it on this computer instead, close this and use File › Download Project.").into();
            self.account.open = true;
            return;
        }
        if self.cloud_id.is_empty() {
            self.projects.show_save(&self.name.clone());
            self.cloud.refresh(ctx);
        } else if let Some(s) = self.cloud_saving.iter_mut().find(|s| s.doc == self.doc_id).filter(|_| self.cloud.busy > 0) {
            s.again = true; // goes out when the one on its way is answered: until then this drawing's version isn't known
        } else if self.cloud.busy > 0 && self.cloud_saving.iter().any(|s| s.id == self.cloud_id) {
            // the same project from another tab: answers name the project only, so one at a time (`cloud_next`)
            let doc = self.doc_id;
            self.cloud_wait.retain(|d| *d != doc);
            self.cloud_wait.push(doc);
        } else {
            self.cloud_sent(&self.cloud_id.clone(), &self.name.clone());
            self.cloud.save_version(ctx, &self.cloud_id.clone(), &self.name.clone(), None, &project::save_project(&self.canvas.doc), self.cloud_rev, false);
        }
    }

    /// The save of a drawing that waited for another tab's of the same project, once that one is answered.
    fn cloud_next(&mut self, ctx: &egui::Context) {
        let Some(&doc) = self.cloud_wait.first() else { return };
        let going_up = |id: &str| self.cloud.busy > 0 && self.cloud_saving.iter().any(|s| s.id == id);
        if doc == self.doc_id {
            if !going_up(&self.cloud_id) {
                self.cloud_wait.remove(0);
                self.save_to_cloud(ctx);
            }
        } else if let Some(d) = self.tabs.iter().flatten().find(|d| d.id == doc && !d.cloud_id.is_empty()) {
            if !going_up(&d.cloud_id) {
                let (id, name, base, rev, json) = (d.cloud_id.clone(), d.name.clone(), d.cloud_rev, d.canvas.rev, project::save_project(&d.canvas.doc));
                self.cloud_wait.remove(0);
                self.cloud_saving.push(CloudSave { id: id.clone(), name: name.clone(), doc, rev, again: false });
                self.cloud.save_version(ctx, &id, &name, None, &json, base, false);
            }
        } else {
            self.cloud_wait.remove(0); // closed, or no account project any more
        }
    }

    fn account_ui(&mut self, ctx: &egui::Context) {
        self.account.show(ctx, &mut self.cloud);
    }

    /// Bits / machines changed locally: upload once the account copy has been merged in
    fn sync_library(&mut self, ctx: &egui::Context) {
        if crate::library::take_not_saved() {
            self.message = i18n::t(crate::library::NOT_WRITTEN).into(); // (signed in or not)
        }
        if !self.cloud.signed_in() {
            self.lib_ready = false;
            self.lib_sync = Default::default();
            self.shares.clear(); // the names and senders are the account's, not the next person's
            return;
        }
        if !self.lib_ready {
            return;
        }
        if crate::library::rev() != self.lib_pushed {
            self.lib_pushed = crate::library::rev();
            self.lib_asked &= self.cloud.busy > 0; // (the question found no connection: this change asks again)
            self.lib_sync.iter_mut().for_each(|s| s.0 = true);
        }
        let who = self.cloud.user.as_ref().map(|u| u.email.clone()).unwrap_or_default();
        for (kind, s) in crate::library::KINDS.iter().zip(&mut self.lib_sync) {
            s.1 &= self.cloud.busy > 0; // no connection: nothing is on its way any more, and the next change tries again
            if s.0 && !s.1 {
                s.0 = false;
                let base = crate::library::base(&who, kind);
                // (no number although the server counts: it could not be written down here, and without it this list would go
                // over what other computers added)
                let send = crate::library::to_send(&who, kind);
                if send && (base.is_some() || !self.lib_counts) {
                    s.1 = true;
                    self.cloud.push_library(ctx, kind, crate::library::local(kind), base);
                } else if send && !std::mem::replace(&mut self.lib_asked, true) {
                    self.cloud.fetch_library(ctx); // its answer puts the two together, and that goes up
                }
            }
        }
    }
    fn lib_merge(&mut self, who: &str, l: &gcarve_ui::cloud::LibraryList) {
        if !crate::library::from_account(who, &l.kind, l.list.as_ref(), l.rev, l.unbased) {
            self.message = i18n::t(crate::library::NOT_WRITTEN).into();
        }
    }
    /// The account answered an upload; `newer`: with a list of another computer, so the merged one goes up, but not for ever.
    fn lib_answered(&mut self, who: &str, kind: &str, newer: bool) {
        if self.cloud.user.as_ref().is_none_or(|u| u.email != who) {
            return; // somebody else is signed in by now
        }
        let s = &mut self.lib_sync[usize::from(kind == "machines")];
        s.1 = false;
        s.2 = if newer { s.2 + 1 } else { 0 };
        if newer && s.2 <= 5 {
            s.0 = true;
        } else if newer {
            s.2 = 0; // the next change of the library, or the next start, tries again
        }
    }

    /// Help ▸ Shared with Me: bits and machines other users sent, to add or turn down
    /// Someone else's project (community, shared with me) in a tab of its own: unsaved, no file or cloud copy yet, so
    /// a save makes it the user's own.
    /// (A stranger's project never makes GCarve open a file of this computer or a network share: `rehydrate` is for one's own.)
    fn open_copy(&mut self, d: gcarve_core::document::Document, name: &str) {
        self.open_target();
        self.canvas = Canvas::with_doc(d);
        self.canvas.hit_scale = self.cam.prefs.hit_scale();
        self.canvas.apply_bindings();
        self.canvas.dirty = true;
        self.gen_rev = self.canvas.rev.wrapping_sub(1);
        self.project_path = None;
        self.cloud_id = String::new();
        self.cloud_rev = 0;
        self.name = name.to_string();
    }

    /// File › Share Project…: the open project, as saved, to another GCarve user's Shared with Me
    fn share_project_ui(&mut self, ctx: &egui::Context) {
        let Some(mut b) = self.share_project.take() else { return };
        let mut open = true;
        let (doc, name) = (&self.canvas.doc, self.name.clone());
        crate::widgets::Dialog::new(i18n::t("Share Project")).id("shareproject").open(&mut open).width(460.0).show(ctx, |ui| {
            ui.label(i18n::tf("Send “{name}” to someone who uses GCarve. It waits in their Help › Shared with Me until they open it; they get their own copy (bits, toolpaths and board included) and can switch it to their machine.", &[("name", &name)]));
            ui.add_space(6.0);
            b.ui(ui, &mut self.cloud, i18n::t("the project"), "project", &name, || serde_json::from_str(&project::save_project(&dialogs::community::for_sharing(doc))).unwrap_or_default());
            dialogs::community::what_goes_along(ui);
        });
        if open && b.is_open() {
            self.share_project = Some(b);
        }
    }

    /// What was shared is here: only now it goes off the list (it was gone when the download broke).
    fn share_arrived(&mut self, ctx: &egui::Context) {
        let message = self.message.clone();
        match std::mem::take(&mut self.share_taking) {
            0 => self.cloud.fetch_shares(ctx),
            id => self.cloud.take_share(ctx, id, false),
        }
        self.message = message;
    }

    fn shares_ui(&mut self, ctx: &egui::Context) {
        if !self.shares_open {
            return;
        }
        let mut open = true;
        let mut take = None;
        crate::widgets::Dialog::new(i18n::t("Shared with me")).id("shares").open(&mut open).close_footer().width(480.0).show(ctx, |ui| {
            if self.shares.is_empty() {
                ui.label(RichText::new(i18n::t("Nothing waiting. When someone shares a project, bits or a machine with your email, it shows here.")).color(theme::text_dim()));
            }
            for s in &self.shares {
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.label(RichText::new(&s.name).family(crate::widgets::bold_family()));
                        let what = match s.kind.as_str() { "machines" => i18n::t("Machine"), "project" => i18n::t("Project"), _ => i18n::t("Bits") };
                        ui.label(RichText::new(i18n::tf("{what} from {sender}", &[("what", &what), ("sender", &s.from)])).small().color(theme::text_dim()));
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if self.share_no == s.id {
                            match crate::widgets::sure(ui, i18n::t("Remove it for good?"), i18n::t("Remove")) {
                                Some(true) => take = Some((s.id, false)),
                                Some(false) => self.share_no = 0,
                                None => {}
                            }
                            return;
                        }
                        if ui.button(i18n::t("No thanks")).clicked() {
                            self.share_no = s.id;
                        }
                        if ui.add(egui::Button::new(egui::RichText::new(if s.kind == "project" { i18n::t("Open") } else { i18n::t("Add to my library") }).color(theme::ON_ACCENT)).fill(theme::accent())).clicked() {
                            take = Some((s.id, true));
                        }
                    });
                });
                ui.separator();
            }
        });
        if let Some((id, accept)) = take {
            self.take_shared(ctx, id, accept);
        }
        if !open {
            self.shares_open = false;
        }
    }

    fn take_shared(&mut self, ctx: &egui::Context, id: i64, accept: bool) {
        if self.share_taking != 0 && self.cloud.busy > 0 {
            // the answer doesn't say which one it is about: the first one's took the second off the account's list
            self.message = i18n::t("One moment: the item before this one is still on its way").into();
            return;
        }
        self.shares.retain(|s| s.id != id);
        self.share_taking = if accept { id } else { 0 };
        self.cloud.take_share(ctx, id, accept);
    }

    fn cloud_ui(&mut self, ctx: &egui::Context) {
        use dialogs::projects::Action;
        let Some(act) = self.projects.ui(ctx, &mut self.cloud, &self.cloud_id) else { return };
        let json = || project::save_project(&self.canvas.doc);
        match act {
            Action::Open(id) => {
                self.reopen = None;
                self.cloud.open_version(ctx, &id);
            }
            Action::SaveNew(name, folder) => {
                let j = json();
                self.cloud_sent("", &name);
                self.cloud.save_version(ctx, "", &name, Some(&folder), &j, 0, false);
            }
            Action::Replace(id) => {
                let name = self.projects.name.trim().to_string();
                let j = json();
                self.cloud_sent(&id, &name);
                // the list's version: when a newer one landed since it was read, this asks too
                let rev = self.cloud.projects.iter().find(|p| p.id == id).map_or(0, |p| p.rev);
                self.cloud.save_version(ctx, &id, &name, None, &j, rev, true);
            }
            Action::FromComputer => self.files.pick(ctx, false),
            Action::Download => files::save(&format!("{}.tlp", self.name), files::project_file(&self.canvas.doc), self.files.msg_tx.clone()),
        }
    }

}

/// The showcase sign as the demo: the lettering's clearance bit doesn't fit its narrow flats (a warning in the
/// showcase, which the goldens keep), so the demo leaves the V-bit to clear them and opens without warnings.
/// Help improve GCarve (Preferences and the one-time card): usage counts, activity and problem reports, kept per device
pub(crate) fn set_help_improve(on: bool) {
    gcarve_ui::cloud::set_reports(on);
    if on { crate::store::remove("reports-off") } else { crate::store::save("reports-off", "1") }
}

/// the shared card's words (gcarve_ui::cloud::data_notice translates them with `i18n::t`): listed here so the language
/// packs carry them
#[allow(dead_code)]
const DATA_NOTICE_TEXT: [&str; 7] = ["Usage and problem reports", "To make {app} better, it sends which features get used and a short report when something goes wrong: the error message, the app's version and your platform, and your account if you're signed in.", "Never your designs, file names or paths. Problem reports are kept for 30 days.", "Help improve {app}: send usage and problem reports", "Delete my data", "Privacy policy", "Got it"]; // i18n

/// `doc` with the open toolpath dialog's unsaved settings in place (`i` None = a new toolpath at the end)
fn with_draft(doc: &gcarve_core::document::Document, i: Option<usize>, op: &gcarve_core::document::Op) -> gcarve_core::document::Document {
    let mut doc = doc.clone();
    match i.filter(|&i| i < doc.ops.len()) {
        Some(i) => doc.ops[i] = op.clone(),
        None => doc.ops.push(op.clone()),
    }
    doc
}

/// Toolpaths being worked out on a second thread from a copy of the drawing (desktop; the browser has no second
/// thread). The answer comes back over the channel and wakes the window.
struct GenJob {
    draft: Option<(Option<usize>, gcarve_core::document::Op)>,
    want: Vec<bool>,
    rev: u64,
    rx: std::sync::mpsc::Receiver<pipeline::Generated>,
}

impl GenJob {
    fn start(ctx: egui::Context, doc: &gcarve_core::document::Document, draft: Option<(Option<usize>, gcarve_core::document::Op)>, want: Vec<bool>, rev: u64) -> Option<Self> {
        let doc = match &draft {
            Some((i, op)) => with_draft(doc, *i, op),
            None => doc.clone(),
        };
        let (tx, rx) = std::sync::mpsc::channel();
        let w = want.clone();
        // the main thread's stack size: the V-carve walk goes deep on busy drawings
        std::thread::Builder::new()
            .name("gcarve-toolpaths".into())
            .stack_size(16 << 20)
            .spawn(move || {
                let _ = tx.send(pipeline::regenerate_some(&doc, &|i| w[i]));
                ctx.request_repaint();
            })
            .ok()?;
        Some(GenJob { draft, want, rev, rx })
    }
}

/// Toolpaths worked out one per frame (each op is independent of the others' results), so the progress card can say
/// which one it is on between them
struct GenStep {
    doc: gcarve_core::document::Document,
    draft: Option<(Option<usize>, gcarve_core::document::Op)>,
    want: Vec<bool>,
    rev: u64,
    next: usize,
    started: bool,
    acc: pipeline::Generated,
}

impl GenStep {
    fn new(doc: &gcarve_core::document::Document, draft: Option<(Option<usize>, gcarve_core::document::Op)>, want: Vec<bool>, rev: u64) -> Self {
        let doc = match &draft {
            Some((i, op)) => with_draft(doc, *i, op),
            None => doc.clone(),
        };
        let mut g = GenStep { doc, draft, want, rev, next: 0, started: false, acc: pipeline::Generated { paths: Vec::new(), warnings: Vec::new(), minutes: Vec::new(), draft_tool: -1 } };
        g.skip();
        g
    }
    /// past the toolpaths not wanted (they stay empty, as regenerate_some leaves them)
    fn skip(&mut self) {
        while self.next < self.want.len() && !self.want[self.next] {
            self.acc.paths.push(Vec::new());
            self.acc.minutes.push(0.0);
            self.next += 1;
        }
    }
    fn work_one(&mut self) {
        if self.next >= self.want.len() {
            return;
        }
        let i = self.next;
        let held = self.acc.paths.iter().flatten().map(|t| t.moves.len()).sum();
        let one = pipeline::regenerate_beside(&self.doc, &|j| j == i, held);
        self.acc.paths.push(one.paths.into_iter().nth(i).unwrap_or_default());
        self.acc.minutes.push(one.minutes.get(i).copied().unwrap_or(0.0));
        self.acc.warnings.extend(one.warnings);
        self.next += 1;
        self.skip();
    }
    /// the name of the toolpath it works on next
    fn now_on(&self) -> Option<String> {
        self.doc.ops.get(self.next).map(|o| o.name.clone())
    }
    fn progress(&self) -> f32 {
        let total = self.want.iter().filter(|w| **w).count().max(1);
        let done = self.want[..self.next.min(self.want.len())].iter().filter(|w| **w).count();
        done as f32 / total as f32
    }
}

/// How long a quit waits for a save that never answers, seconds.
const QUIT_WAIT: f64 = 60.0;

/// The "please wait" card over `rect`: a title and a bar (`progress` 0..1, None = no number, the bar half full).
fn busy_card(p: &egui::Painter, rect: egui::Rect, title: &str, progress: Option<f32>) {
    p.rect_filled(rect, 0.0, theme::canvas_bg().gamma_multiply(0.85));
    let card = egui::Rect::from_center_size(rect.center(), egui::vec2(320.0, 84.0));
    p.rect_filled(card, 8.0, theme::panel());
    p.text(card.center_top() + egui::vec2(0.0, 24.0), egui::Align2::CENTER_CENTER, title, theme::font(14.0), theme::text());
    let bar = egui::Rect::from_min_size(card.left_bottom() + egui::vec2(24.0, -34.0), egui::vec2(card.width() - 48.0, 6.0));
    p.rect_filled(bar, 3.0, theme::text().gamma_multiply(0.15));
    let f = progress.unwrap_or(0.5);
    p.rect_filled(egui::Rect::from_min_size(bar.min, egui::vec2(bar.width() * f.clamp(0.02, 1.0), bar.height())), 3.0, theme::mode_simulate());
    if let Some(f) = progress {
        p.text(card.center_bottom() + egui::vec2(0.0, -14.0), egui::Align2::CENTER_CENTER, format!("{:.0}%", f * 100.0), theme::font(11.0), theme::text_dim());
    }
}

pub(crate) fn demo_project() -> Vec<u8> {
    let raw = include_bytes!("../../../samples/showcase.tlp");
    let Ok(mut v) = serde_json::from_slice::<serde_json::Value>(raw) else { return raw.to_vec() };
    if let Some(ops) = v["ops"].as_array_mut() {
        for op in ops.iter_mut() {
            if op["type"] == "vcarve" {
                op["clearTool"] = (-1).into();
            }
        }
        // the showcase lists the cut-out first; a real job cuts the part free last
        ops.sort_by_key(|op| op["name"] == "Cut out");
    }
    // plain GRBL, like a new drawing: a first export from the demo is never another machine's dialect
    if let Some(m) = v["material"].as_object_mut() {
        m.insert("post".into(), "grbl-in".into());
    }
    for sh in v["sheets"].as_array_mut().into_iter().flatten() {
        sh["post"] = "grbl-in".into();
    }
    serde_json::to_vec(&v).unwrap_or_else(|_| raw.to_vec())
}


/// the last few commands run, for crash reports (a panic alone says where, never what the user was doing)
static TRAIL: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

fn note_command(id: &str) {
    if let Ok(mut t) = TRAIL.lock() {
        // command ids only (texts typed into a name or a sheet name stay out of the report)
        t.push(id.split(':').next().unwrap_or(id).chars().take(40).collect());
        if t.len() > 8 {
            t.remove(0);
        }
    }
}

/// "after: open, zoomboard, job" (empty when nothing ran yet)
pub fn command_trail() -> String {
    TRAIL.lock().map(|t| if t.is_empty() { String::new() } else { format!("after: {}", t.join(", ")) }).unwrap_or_default()
}

/// The ticks of `old` for the toolpaths there are now: each toolpath is found again unchanged, by a name nobody else has, or
/// at its place when none came or went. A new one joins only an export of everything.
fn follow_ticks(old: &[gcarve_core::document::Op], ticks: &[bool], now: &[gcarve_core::document::Op], folder: bool) -> Vec<bool> {
    let all = !folder && ticks.iter().all(|t| *t);
    let mut free: Vec<usize> = (0..old.len()).collect();
    let mut found: Vec<Option<usize>> = now.iter().map(|o| free.iter().position(|&k| old[k] == *o).map(|i| free.remove(i))).collect();
    let once = |l: &[gcarve_core::document::Op], n: &str| l.iter().filter(|o| o.name == n).count() == 1;
    for (i, o) in now.iter().enumerate().filter(|(_, o)| once(old, &o.name) && once(now, &o.name)) {
        if let (None, Some(f)) = (found[i], free.iter().position(|&k| old[k].name == o.name)) {
            found[i] = Some(free.remove(f));
        }
    }
    let same = old.len() == now.len();
    (0..now.len()).map(|i| match found[i].or(Some(i).filter(|k| same && free.contains(k))) {
        Some(k) => ticks.get(k).copied().unwrap_or(false),
        None => all && now[i].visible,
    }).collect()
}

/// Two files typed with one name: the second would take the first one's place. It gets "_2".
fn different_names(names: &mut [String], planned: &[&str]) {
    let mut taken = std::collections::HashSet::new();
    for (n, plan) in names.iter_mut().zip(planned) {
        let whole = pipeline::clean_file_name(n, plan);
        let (stem, ext) = whole.rsplit_once('.').map_or((whole.as_str(), String::new()), |(s, e)| (s, format!(".{e}")));
        let free = (1..).map(|k| if k == 1 { whole.clone() } else { format!("{stem}_{k}{ext}") }).find(|c| !taken.contains(&c.to_lowercase())).unwrap_or_default();
        taken.insert(free.to_lowercase());
        *n = free;
    }
}

/// the app as MCP sees it (mcp.rs): the open drawing, its post, the menu commands
struct McpHost<'a>(&'a mut App);

impl crate::mcp::McpApp for McpHost<'_> {
    fn canvas(&mut self) -> &mut Canvas {
        &mut self.0.canvas
    }
    fn post(&self) -> gcarve_core::postdef::PostDef {
        pipeline::active_post(&self.0.canvas.doc, &|id| self.0.posts.find(id))
    }
    fn post_missing(&self) -> Option<String> {
        self.0.post_missing()
    }
    fn project(&self) -> String {
        self.0.name.clone()
    }
    fn commands(&self) -> Vec<(String, String)> {
        let posts: Vec<(String, String)> = self.0.posts.all().into_iter().map(|(p, _)| (p.id, p.name)).collect();
        palette::commands(&posts, &self.0.canvas.doc.material.post, &[]).into_iter().map(|c| (c.id, format!("{}: {}", c.cat, c.text))).collect()
    }
    fn run(&mut self, id: &str) {
        self.0.shell.push(id.to_string());
    }
    fn open(&mut self, path: &str, import: bool) -> Result<String, String> {
        let p = std::path::PathBuf::from(path);
        let bytes = std::fs::read(&p).map_err(|e| format!("cannot read {path}: {e}"))?;
        let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        self.0.open_picked(files::Picked { name, bytes, path: Some(p), import });
        Ok(self.0.message.clone())
    }
    #[cfg(not(target_arch = "wasm32"))]
    fn save(&mut self, path: Option<&str>) -> Result<String, String> {
        let p = path.map(std::path::PathBuf::from).or_else(|| self.0.project_path.clone()).ok_or("this drawing was never saved: give a path ending in .tlp")?;
        let p = files::project_path(&p);
        if p.exists() && self.0.project_path.as_ref() != Some(&p) {
            return Err(format!("{} is another file already: choose a new name, or open that file first", p.display()));
        }
        gcarve_ui::store::write_file(&p, &files::project_file(&self.0.canvas.doc)).map_err(|e| format!("cannot save {}: {e}", p.display()))?;
        self.0.moves_to(self.0.doc_id, &p);
        self.0.name = p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        self.0.canvas.dirty = false;
        self.0.recent = files::add_recent(&p);
        self.0.project_path = Some(p.clone());
        Ok(format!("saved {}", p.display()))
    }
    #[cfg(target_arch = "wasm32")]
    fn save(&mut self, _path: Option<&str>) -> Result<String, String> {
        Err("not in the browser".into())
    }
    fn new_drawing(&mut self, name: &str) {
        self.0.open_target();
        self.0.name = name.to_string();
        self.0.gen_rev = self.0.canvas.rev.wrapping_sub(1);
        self.0.shell.push("zoom:board");
    }
}

/// macOS 26: once the window is being taken down, AppKit's Touch Bar bookkeeping can throw ("Cannot remove an
/// observer … nextResponder", egui#2768) and the close button ends in "GCarve quit unexpectedly". Everything is
/// saved by now, so the process ends here, before that teardown starts.
pub(crate) fn end_process_on_mac() {
    #[cfg(all(target_os = "macos", not(test)))]
    std::process::exit(0);
}

#[cfg(test)]
impl App {
    /// the account window, signed in with a made-up account on `plan`
    pub(crate) fn test_account(&mut self, plan: &str) {
        self.cloud.user = Some(gcarve_ui::cloud::User { email: "maker@example.com".into(), role: "user".into() });
        self.cloud.ent.plan = plan.into();
        self.account.open = true;
    }
    /// ui_e2e.rs: run a menu command as its menu row does
    pub(crate) fn test_push(&mut self, id: &str) {
        self.shell.push(id.to_string());
    }
    /// where a board point is on the screen (the drawing's view)
    pub(crate) fn test_to_screen(&self, x: f64, y: f64) -> Option<egui::Pos2> {
        self.canvas.view.as_ref().map(|v| v.to_screen(gcarve_core::geom::pt(x, y)))
    }
    pub(crate) fn test_relief_pick(&self) -> i32 {
        self.canvas.relief_pick
    }
    /// (tabs placed by hand, evenly spaced tabs shown) on the drawing while a Profile form is open
    pub(crate) fn test_tab_marks(&self) -> (Vec<[f64; 2]>, Vec<[f64; 2]>) {
        (self.canvas.tab_marks.clone(), self.canvas.tab_marks_auto.clone())
    }
    pub(crate) fn test_view_3d(&self) -> bool {
        self.view_3d
    }
    pub(crate) fn test_board_thickness(&mut self, t: f64) {
        self.canvas.doc.material.t = t;
        self.canvas.mutated();
    }
    pub(crate) fn test_cut_out(&mut self) {
        self.canvas.cut_out_models();
    }

    pub(crate) fn test_design3d(&self) -> bool {
        self.shell.design3d
    }
    /// where the drawing area is on screen (layout tests)
    #[cfg(test)]
    pub(crate) fn test_canvas_rect(&self) -> egui::Rect {
        self.shell.canvas_rect
    }
    /// the drawing tool in hand, as its command id
    #[cfg(test)]
    pub(crate) fn test_tool(&self) -> &'static str {
        tool_id(self.canvas.tool)
    }
    pub(crate) fn test_doc(&self) -> gcarve_core::document::Document {
        self.canvas.doc.clone()
    }
    /// ui_e2e.rs: put toolpath i in a folder, as Move to does
    pub(crate) fn test_op_folder(&mut self, i: usize, folder: &str) {
        self.canvas.doc.ops[i].op_group = folder.into();
        self.canvas.touch();
    }
    /// ui_e2e.rs: the files File › Export would write now (every toolpath worked out first, as Export does)
    /// and the toolpath warnings
    pub(crate) fn test_export(&mut self) -> (Option<pipeline::ExportResult>, Vec<String>) {
        self.full_gen();
        (self.export_files(0.0, None), self.gen.as_ref().map(|g| g.warnings.clone()).unwrap_or_default())
    }
    /// ui_e2e.rs: open the toolpath form on toolpath i, as Edit does; whether a form is open
    pub(crate) fn test_edit_op(&mut self, i: usize) {
        self.cam.op = Some(dialogs::op::OpDialog::edit(&self.canvas.doc, i, &[]));
    }
    pub(crate) fn test_op_open(&self) -> bool {
        self.cam.op.is_some()
    }
    pub(crate) fn test_new_tab(&mut self) {
        self.new_tab();
    }
    /// ui_e2e.rs: start a cloud save against `base`; is a quit waiting for a save
    pub(crate) fn test_cloud_save(&mut self, ctx: &egui::Context, base: &str) {
        self.cloud.base = base.into();
        self.cloud.save_project(ctx, "", "x", None, "{}");
    }
    /// ui_e2e.rs: the save flows without a dialog or a server
    pub(crate) fn test_file(&mut self, name: &str, path: Option<&str>) {
        (self.name, self.project_path, self.canvas.dirty) = (name.into(), path.map(Into::into), true);
    }
    pub(crate) fn test_ids(&self) -> (u64, u64, String, Option<PathBuf>, String, bool) {
        (self.doc_id, self.canvas.rev, self.name.clone(), self.project_path.clone(), self.cloud_id.clone(), self.canvas.dirty)
    }
    pub(crate) fn test_tab(&mut self, i: usize) -> usize {
        self.switch_tab(i);
        self.tabs.len()
    }
    pub(crate) fn test_close_then_save_as(&mut self, ctx: &egui::Context, answers: &[(u64, u64, Option<&str>)]) {
        self.after_save = Some((self.doc_id, Pending::CloseTab(self.doc_id)));
        for (doc, rev, path) in answers {
            self.saved_as(*doc, *rev, path.map(Into::into), ctx);
        }
    }
    pub(crate) fn test_cloud_sent(&mut self, id: &str, name: &str) {
        let on_their_way = std::mem::take(&mut self.cloud_saving); // (no request is really running here)
        self.cloud_sent(id, name);
        self.cloud_saving.splice(0..0, on_their_way);
    }
    pub(crate) fn test_cloud_landed(&mut self, id: &str, name: &str) {
        self.cloud_landed(&egui::Context::default(), id, name, 1);
    }
    /// review_1224_tests.rs: this drawing as opened from the account at `base`, signed in there
    pub(crate) fn test_from_account(&mut self, base: &str, id: &str, name: &str, rev: i64) {
        self.cloud.base = base.into();
        self.cloud.user = Some(gcarve_ui::cloud::User { email: "maker@example.com".into(), role: "user".into() });
        (self.cloud_id, self.name, self.cloud_rev, self.canvas.dirty) = (id.into(), name.into(), rev, true);
    }
    pub(crate) fn test_save_online(&mut self, ctx: &egui::Context) {
        self.save_to_cloud(ctx);
    }
    /// (version, unsaved, questions waiting, saves on their way)
    pub(crate) fn test_account_state(&self) -> (i64, bool, usize, usize) {
        (self.cloud_rev, self.canvas.dirty, self.refused.len(), self.cloud_saving.len())
    }
    pub(crate) fn test_recovery(&mut self, name: &str) {
        self.recover = Some(crate::recover::Recovery { name: name.into(), time_ms: 1.0, json: project::save_project(&self.canvas.doc) });
    }
    pub(crate) fn test_quit_waiting(&self) -> bool {
        self.quit_wait.is_some()
    }
    /// ui_e2e.rs: open a project as File › Open does
    pub(crate) fn test_open(&mut self, name: &str, bytes: &[u8]) {
        self.open_picked(files::Picked { name: name.into(), bytes: bytes.to_vec(), path: None, import: false });
    }
}

/// Each running GCarve keeps its own safety copy (two at once shared one, and the second offered the first one's
/// live work as lost). The browser does it by itself.
fn claim_recover() {
    #[cfg(not(target_arch = "wasm32"))]
    crate::recover::claim();
}

#[cfg(test)]
#[path = "review_1224_tests.rs"]
mod review_1224_tests;

#[cfg(test)]
#[path = "review_1223_tests.rs"]
mod review_1223_tests;

#[cfg(test)]
#[path = "v1_1225_tests.rs"]
mod v1_1225_tests;
#[cfg(test)]
#[path = "v1_1225b_tests.rs"]
mod v1_1225b_tests;

#[cfg(test)]
mod demo_tests {
    #[test]
    fn demo_opens_without_warnings() {
        let doc = gcarve_core::project::load_project(std::str::from_utf8(&super::demo_project()).unwrap()).unwrap();
        let gen = gcarve_core::pipeline::regenerate(&doc);
        assert!(gen.warnings.is_empty(), "{:?}", gen.warnings);
        assert_eq!(doc.ops.len(), 7);
        assert_eq!(doc.ops[6].name, "Cut out");
        assert!(gcarve_core::pipeline::order_issues(&doc).is_empty(), "{:?}", gcarve_core::pipeline::order_issues(&doc));
        // the showcase lists the cut-out first but holds the part with tabs: fine. Without tabs it is flagged.
        let mut show = gcarve_core::project::load_project(include_str!("../../../samples/showcase.tlp")).unwrap();
        assert!(gcarve_core::pipeline::order_issues(&show).is_empty());
        show.ops[0].tabs = false;
        let issues = gcarve_core::pipeline::order_issues(&show);
        assert!(issues.len() == 1 && issues[0].contains("Pockets") && issues[0].contains("Cut Later"), "{issues:?}");
    }
}

/// Web build smoke test (deploy-web.sh runs it in headless Chrome before uploading): with `?smoke` in the address
/// the app opens the demo, generates every toolpath, exports and simulates nothing by hand, then writes the result
/// on the page's <body data-smoke>: "SMOKE OK …" or "SMOKE FAIL …". A crash in the browser build (things that only
/// break in wasm, like the system clock) leaves it unset, which the script treats as a failure.
#[cfg(target_arch = "wasm32")]
impl App {
    fn smoke_test(&mut self, ctx: &egui::Context) {
        let Some(win) = web_sys::window() else { return };
        if !win.location().search().is_ok_and(|q| q.contains("smoke")) {
            return;
        }
        ctx.request_repaint(); // keep the frames coming without any input
        let say = |t: String| {
            // on <body data-smoke="…">: the app keeps the page title for the project name
            if let Some(b) = win.document().and_then(|d| d.body()) {
                if b.get_attribute("data-smoke").is_some() {
                    return; // reported once
                }
                let _ = b.set_attribute("data-smoke", &t);
            }
            // and to the test's own web server, whose request log the script reads (headless Chrome can't be asked)
            let origin = win.location().origin().unwrap_or_default();
            ehttp::fetch(ehttp::Request::get(format!("{origin}/smoke-result?{}", t.replace(' ', "+").replace(',', ""))), |_| {});
        };
        if self.frame == 3 {
            self.shell.push("demo");
            return;
        }
        if self.frame <= 3 || self.frame % 20 != 0 || self.canvas.doc.ops.len() < 7 {
            return;
        }
        self.full_gen();
        let Some(gen) = self.gen.as_ref() else { return };
        let cut: usize = gen.paths.iter().flatten().map(|t| t.moves.len()).sum();
        let made = gen.paths.iter().filter(|p| !p.is_empty()).count();
        if self.smoke_step == 0 {
            // stage 1: the demo as it is, exported plain and tiled
            let tiled = self.export_files(0.0, Some(pipeline::Tiling { along_x: true, len: 5.0, overlap: 1.0 })).map_or(0, |r| r.files.len());
            let files = self.export_files(0.0, None).map_or(0, |r| r.files.iter().filter(|f| f.text.len() > 200).count());
            if made < 6 || files == 0 || tiled <= files {
                return say(format!("SMOKE FAIL stage 1: {made} toolpaths, {files} files, {tiled} tiled"));
            }
            // the first-time guide ticks the steps the demo covers (a drawing, a toolpath) and still has the rest to do
            let ticks: Vec<bool> = self.shell.tour.steps(&self.canvas.doc).iter().map(|s| s.4).collect();
            if !(ticks[1] && ticks[2]) || ticks.iter().all(|t| *t) { // [1] the drawing, [2] a toolpath ([0] is the machine)
                return say(format!("SMOKE FAIL stage 1: first-time guide steps {ticks:?}"));
            }
            self.smoke_note = format!("{made} toolpaths {cut} moves {files} files {tiled} tiled");
            // stage 2: the newer options on the same job (raster + two-bit pocket, lead-in + last pass, mirrored sheet)
            let doc = &mut self.canvas.doc;
            let small = doc.tools.iter().position(|t| t.diameter < 0.2 && t.kind == gcarve_core::document::ToolType::EndMill).unwrap_or(0) as i32;
            for op in &mut doc.ops {
                match op.kind {
                    gcarve_core::document::OpType::Pocket => {
                        op.raster = true;
                        op.raster_angle = 30;
                    }
                    gcarve_core::document::OpType::Profile => {
                        op.ramp_in = 0.2;
                        op.allowance = 0.02;
                    }
                    _ => {}
                }
            }
            let mut two = doc.ops.iter().find(|o| o.kind == gcarve_core::document::OpType::Pocket).cloned().unwrap_or_default();
            (two.raster, two.clear_tool, two.tool, two.name) = (false, two.tool, small, "Two-bit".into());
            // and the toolpath kinds the demo doesn't have, on the pocket's shapes
            let vbit = doc.tools.iter().position(|t| t.kind == gcarve_core::document::ToolType::VBit).unwrap_or(0) as i32;
            use gcarve_core::document::OpType as K;
            for (kind, name, tool, depth) in [(K::Inlay, "Inlay", vbit, 0.1), (K::Chamfer, "Chamfer", vbit, 0.05), (K::Prism, "Prism", vbit, 0.1), (K::Texture, "Texture", two.clear_tool, 0.04)] {
                doc.ops.push(gcarve_core::document::Op { kind, name: name.into(), tool, depth, flat_depth: if kind == K::Inlay { 0.1 } else { 0.0 }, glue_gap: 0.02, inlay_margin: 0.5, clear_tool: -1, raster: false, ramp_length: 0.5, stepover: 0.8, ..two.clone() });
            }
            doc.ops.push(two);
            self.canvas.touch();
            self.smoke_step = 1;
        } else if self.canvas.doc.ops.len() >= 12 && gen.paths.len() >= 12 {
            let two_bit = gen.paths.last().map_or(0, Vec::len);
            let files = self.export_files(0.0, None).map_or(0, |r| r.files.len());
            let n = gen.paths.len();
            let empty: Vec<&str> = (n - 5..n - 1).filter(|&i| gen.paths[i].is_empty()).map(|i| self.canvas.doc.ops[i].name.as_str()).collect();
            if made < 11 || two_bit < 2 || files == 0 || cut == 0 || !empty.is_empty() {
                return say(format!("SMOKE FAIL stage 2: {made} toolpaths, two-bit pocket {two_bit} paths, {files} files, nothing from: {}", empty.join(" ")));
            }
            // stage 3: how long the browser build takes on a busy drawing (250 star shapes, pocket + V-carve + cut out);
            // reported in the result line so a deploy shows the browser's speed, not the desktop's
            use gcarve_core::document::{Document, Op, OpType as K};
            let mut big = Document::default();
            big.tools = self.canvas.doc.tools.clone();
            big.material.w = 30.0;
            big.material.h = 12.0;
            big.material.t = 0.75;
            let mut ids = Vec::new();
            for k in 0..250 {
                let (cx, cy) = (1.0 + 1.1 * f64::from(k % 25), 1.0 + 1.1 * f64::from(k / 25));
                let pts: Vec<_> = (0..40)
                    .map(|i| {
                        let a = f64::from(i) / 40.0 * std::f64::consts::TAU;
                        let r = 0.4 * if i % 2 == 0 { 1.0 } else { 0.75 };
                        gcarve_core::geom::pt(cx + r * a.cos(), cy + r * a.sin())
                    })
                    .collect();
                ids.push(big.add(gcarve_core::geom::make_polyline(&pts, true), None));
            }
            let tool_of = |kind| big.tools.iter().position(|t| t.kind == kind).unwrap_or(0) as i32;
            let (em, vb) = (tool_of(gcarve_core::document::ToolType::EndMill), tool_of(gcarve_core::document::ToolType::VBit));
            for (kind, name, tool, depth) in [(K::Pocket, "Pocket", em, 0.25), (K::VCarve, "V-carve", vb, 0.3), (K::Profile, "Cut out", em, 0.75)] {
                big.ops.push(Op { kind, name: name.into(), tool, depth, shape_ids: ids.clone(), ..Default::default() });
            }
            let t0 = js_sys::Date::now();
            let g = pipeline::regenerate(&big);
            let ms = (js_sys::Date::now() - t0) as u64;
            let big_moves: usize = g.paths.iter().flatten().map(|t| t.moves.len()).sum();
            if big_moves == 0 {
                return say("SMOKE FAIL stage 3: the busy drawing made no toolpaths".into());
            }
            say(format!("SMOKE OK {} then options: {made} toolpaths {cut} moves {files} files; busy drawing 250 shapes {big_moves} moves in {ms} ms", self.smoke_note));
        }
    }
}

#[cfg(all(feature = "screenshot", not(target_arch = "wasm32")))]
impl App {
    /// Dev video: once the simulation is built, for each frame i seek to i / n, ask for a screenshot, wait for it, write
    /// `frame_NNNN.png`, orbit the 3D view a little, go on; exits after the last one. ffmpeg turns the folder into a video.
    fn movie_tick(&mut self, ctx: &egui::Context) {
        let Some((dir, i, n, waiting)) = &mut self.movie else { return };
        ctx.request_repaint();
        if !self.player.ready() || self.player.preparing().is_some() {
            return;
        }
        if *waiting {
            let shot = ctx.input(|inp| inp.events.iter().find_map(|e| if let egui::Event::Screenshot { image, .. } = e { Some(image.clone()) } else { None }));
            if let Some(img) = shot {
                let _ = std::fs::create_dir_all(&*dir);
                let _ = std::fs::write(dir.join(format!("frame_{:04}.png", *i)), crate::shot::png_bytes(&img));
                *i += 1;
                *waiting = false;
                if *i >= *n {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
            return;
        }
        // pace: each toolpath gets a share of the video by the square root of its minutes, so the long pocket does not
        // swallow it; inside a toolpath the time runs evenly
        let u = (*i as f64 / (*n - 1).max(1) as f64).min(1.0);
        let mins: Vec<f64> = self.gen.as_ref().map_or_else(Vec::new, |g| g.minutes.clone());
        let (total, wsum): (f64, f64) = (mins.iter().sum(), mins.iter().map(|m| m.sqrt()).sum());
        let f = if total <= 0.0 || wsum <= 0.0 {
            u
        } else {
            let (mut w0, mut m0, mut f) = (0.0, 0.0, 1.0);
            for (k, m) in mins.iter().enumerate() {
                let w = m.sqrt() / wsum;
                if u <= w0 + w || k + 1 == mins.len() {
                    f = (m0 + ((u - w0) / w.max(1e-9)).clamp(0.0, 1.0) * m) / total;
                    break;
                }
                w0 += w;
                m0 += m;
            }
            f
        };
        self.player.pause();
        self.player.seek(f, ctx);
        self.view3d.yaw = -35.0 + 60.0 * u; // a slow turn round the board
        *waiting = true;
        ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::default()));
    }
}



#[cfg(test)]
mod gen_step_tests {
    /// one toolpath per frame behind the progress card gives exactly what working them all out at once gives
    #[test]
    fn toolpaths_worked_out_one_per_frame_match_all_at_once() {
        let doc = gcarve_core::project::load_project(std::str::from_utf8(&super::demo_project()).unwrap()).unwrap();
        let n = doc.ops.len();
        let want: Vec<bool> = (0..n).map(|i| i != 1).collect(); // one left out, as while drawing
        let mut g = super::GenStep::new(&doc, None, want.clone(), 0);
        let mut seen = Vec::new();
        while g.next < n {
            seen.push((g.now_on(), g.progress()));
            g.work_one();
        }
        assert_eq!(g.progress(), 1.0);
        assert!(seen.windows(2).all(|w| w[0].1 < w[1].1), "the bar only grows: {seen:?}");
        let all = gcarve_core::pipeline::regenerate_some(&doc, &|i| want[i]);
        assert_eq!(g.acc.paths, all.paths);
        assert_eq!(g.acc.minutes, all.minutes);
        assert_eq!(g.acc.warnings, all.warnings);
    }

    /// the second thread hands back exactly what working them out in the frame gives
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn toolpaths_from_the_second_thread_match_the_ones_worked_out_in_place() {
        let doc = gcarve_core::project::load_project(std::str::from_utf8(&super::demo_project()).unwrap()).unwrap();
        let want = vec![true; doc.ops.len()];
        let job = super::GenJob::start(eframe::egui::Context::default(), &doc, None, want.clone(), 7).unwrap();
        let got = job.rx.recv_timeout(std::time::Duration::from_secs(120)).unwrap();
        let all = gcarve_core::pipeline::regenerate(&doc);
        assert_eq!((got.paths, got.minutes, got.warnings), (all.paths, all.minutes, all.warnings));
    }
}
