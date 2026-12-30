//! The Control window, laid out like app/ControlMain.qml: header (transport, connect, state, STOP), left = position /
//! zero / jog / touch plate / macros, centre = program preview + console, right = program / start / hold / overrides.
//! Safety: Start opens the start check (errors block, warnings need a tick), STOP = feed hold + reset, jogging only
//! when idle, M5 is appended when the program leaves the spindle on.

#[allow(unused_imports)] // a file may only use it under one cfg
use gcarve_ui::i18n;
use eframe::egui::{self, Color32, RichText};
use crate::widgets::TipExt;
use gcarve_core::gcode::Vec3;

use super::link::Link;
use super::preview::Preview;
use super::Settings;
use crate::files::Files;
use crate::icons::IconButton;
use crate::theme;

const OK_GREEN: Color32 = Color32::from_rgb(0x3f, 0xbf, 0x7f);
const STOP_RED: Color32 = Color32::from_rgb(0xd2, 0x3c, 0x22);
const AXIS: [Color32; 3] = [Color32::from_rgb(0xff, 0x7a, 0x7a), Color32::from_rgb(0x7b, 0xd8, 0x8f), Color32::from_rgb(0x6c, 0xb6, 0xff)];
/// mm per inch: settings, positions and feeds are inches inside; `Settings::mm` only changes the screen
const MM: f64 = 25.4;
/// jog steps offered, in the screen's unit
const STEPS_IN: [f64; 5] = [0.001, 0.01, 0.1, 1.0, 4.0];
const STEPS_MM: [f64; 5] = [0.01, 0.1, 1.0, 10.0, 100.0];
const TRANSPORTS: [&str; 3] = ["Simulator", "Network (grblHAL)", "USB (serial)"]; // i18n

#[derive(Default)]
struct StartDialog {
    errors: Vec<String>,
    warnings: Vec<String>,
    ack: bool,
    from_on: bool,
    from: String,
}

/// Desktop: the link is also driven between frames. A window that is minimized or covered gets no frames, and the
/// frame loop was the only thing feeding the controller: its buffer ran dry and the bit stood still at depth with the
/// spindle on (inbox #385). Between frames the link sits in `slot` and this thread calls `Link::update`; a frame takes
/// it back for as long as it draws (`.1` = the screen has it; the other one is an empty stand-in).
#[cfg(not(target_arch = "wasm32"))]
struct Keeper {
    slot: std::sync::Arc<std::sync::Mutex<(Link, bool)>>,
    t0: std::time::Instant,
}

#[cfg(not(target_arch = "wasm32"))]
impl Keeper {
    fn new() -> Self {
        let slot = std::sync::Arc::new(std::sync::Mutex::new((Link::default(), true)));
        let (weak, t0) = (std::sync::Arc::downgrade(&slot), std::time::Instant::now());
        std::thread::spawn(move || loop {
            std::thread::sleep(std::time::Duration::from_millis(10));
            let Some(slot) = weak.upgrade() else { return };
            let mut g = slot.lock().unwrap_or_else(|e| e.into_inner());
            if !g.1 {
                g.0.update(t0.elapsed().as_secs_f64());
            }
        });
        Keeper { slot, t0 }
    }
    /// the one clock of the link: the frames and the thread must agree on it
    fn now(&self) -> f64 {
        self.t0.elapsed().as_secs_f64()
    }
    /// start of a frame: the screen holds the link
    fn take(&self, link: &mut Link) {
        let mut g = self.slot.lock().unwrap_or_else(|e| e.into_inner());
        if !g.1 {
            std::mem::swap(link, &mut g.0);
            g.1 = true;
        }
    }
    /// end of a frame: the thread keeps the machine fed until the next one
    fn give(&self, link: &mut Link) {
        let mut g = self.slot.lock().unwrap_or_else(|e| e.into_inner());
        if g.1 {
            std::mem::swap(link, &mut g.0);
            g.1 = false;
        }
    }
}

/// The browser's keeper: the same hand-over, with a 5 ms page timer in place of the thread. A frame comes every 17 to
/// 33 ms (100 on a slow computer) and one buffer full of short 3D moves is cut in less: the bit stood still in the cut.
/// ponytail: the timer shares the page's one thread, so a single very long frame still delays it; a worker if that shows
#[cfg(target_arch = "wasm32")]
struct Keeper {
    slot: std::rc::Rc<std::cell::RefCell<(Link, bool)>>,
}

#[cfg(target_arch = "wasm32")]
impl Keeper {
    fn new() -> Self {
        use wasm_bindgen::{closure::Closure, JsCast};
        let slot = std::rc::Rc::new(std::cell::RefCell::new((Link::default(), true)));
        let weak = std::rc::Rc::downgrade(&slot);
        let tick = Closure::<dyn FnMut()>::new(move || {
            let Some(slot) = weak.upgrade() else { return };
            // a hidden page sent the hold by itself: nothing moves on until it is in front again
            if web_sys::window().and_then(|w| w.document()).is_none_or(|d| d.hidden()) {
                return;
            }
            if let Ok(mut g) = slot.try_borrow_mut() {
                if !g.1 {
                    g.0.update(Self::clock());
                }
            };
        });
        if let Some(w) = web_sys::window() {
            let _ = w.set_interval_with_callback_and_timeout_and_arguments_0(tick.as_ref().unchecked_ref(), 5);
        }
        tick.forget(); // lives as long as the page
        Keeper { slot }
    }
    fn clock() -> f64 {
        web_sys::window().and_then(|w| w.performance()).map_or(0.0, |p| p.now() / 1000.0)
    }
    fn now(&self) -> f64 {
        Self::clock()
    }
    fn take(&self, link: &mut Link) {
        let mut g = self.slot.borrow_mut();
        if !g.1 {
            std::mem::swap(link, &mut g.0);
            g.1 = true;
        }
    }
    fn give(&self, link: &mut Link) {
        let mut g = self.slot.borrow_mut();
        if g.1 {
            std::mem::swap(link, &mut g.0);
            g.1 = false;
        }
    }
}

pub struct ControlApp {
    link: Link,
    keeper: Keeper,
    cfg: Settings,
    files: Files,
    preview: Preview,
    jog_feed: String,
    mdi: String,
    port_text: String,
    serial_ports: Vec<String>,
    ports_at: f64,
    queue: Vec<(String, String)>,
    queue_scan: f64,
    start: Option<StartDialog>,
    /// the window closes (true) or the line is cut (false) once the machine has shown that it stopped
    leave: Option<bool>,
    may_close: bool,
    /// the queue file of the loaded program and when it was written: sent again, it is loaded again
    #[cfg(not(target_arch = "wasm32"))]
    from_queue: Option<(String, std::time::SystemTime)>,
    /// settings dialog buffers (travel x/y/z, plate, probe max, probe feed, lift, warm rpm, warm s)
    settings: Option<[String; 9]>,
    /// spoilboard surfacing dialog buffers (width, length, bit, stepover %, depth per pass, passes, feed, rpm)
    surfacing: Option<[String; 8]>,
    /// bed leveling: grid points across and up
    level_n: [i32; 2],
    /// where the arrow and Page keys never jog: the console and the file list, as drawn last frame
    key_lists: [egui::Rect; 2],
    /// where the header's STOP stands: an open window covers it, so it is drawn again on top there
    stop_rect: egui::Rect,
    /// the last click was in one of them: the keys are theirs until a click elsewhere
    list_clicked: Option<usize>,
    /// the console scrolls by this much on its next draw (arrow / Page keys)
    console_scroll: f32,
    started_at: Option<f64>,
    demo: Option<(u32, f64)>,
    #[cfg_attr(not(feature = "screenshot"), allow(dead_code))]
    shot_frame: u64,
    #[cfg_attr(not(feature = "screenshot"), allow(dead_code))]
    shot_ms: Option<f64>,
}

#[cfg(not(target_arch = "wasm32"))]
fn written(key: &str) -> Option<std::time::SystemTime> {
    std::fs::metadata(key).and_then(|m| m.modified()).ok()
}

fn section(ui: &mut egui::Ui, t: &str) {
    ui.label(RichText::new(t).size(11.0).family(crate::widgets::bold_family()).color(theme::text_dim()));
}
fn dim(ui: &mut egui::Ui, t: impl Into<String>) -> egui::Response {
    ui.label(RichText::new(t).color(theme::text_dim()))
}
fn small_wrap(ui: &mut egui::Ui, t: &str) {
    ui.add(egui::Label::new(RichText::new(t).size(11.0).color(theme::text_dim())).wrap());
}
fn state_color(s: &str) -> Color32 {
    if s == "Idle" {
        OK_GREEN
    } else if s.starts_with("Run") || s == "Jog" || s == "Home" {
        theme::accent()
    } else if s.starts_with("Hold") {
        theme::warning()
    } else if s.starts_with("Alarm") {
        theme::danger()
    } else {
        theme::text_dim()
    }
}
/// a position in inches, as the screen shows it
fn fmt(v: f64, mm: bool) -> String {
    let sp = if v >= 0.0 { " " } else { "" };
    if mm { format!("{sp}{:.3}", v * MM) } else { format!("{sp}{v:.4}") }
}
/// the boxes of the surfacing dialog in the screen's unit
fn surfacing_defaults(mm: bool) -> [String; 8] {
    if mm { ["600", "600", "25", "40", "0.5", "1", "2500", "18000"] } else { ["24", "24", "1.0", "40", "0.02", "1", "100", "18000"] }.map(String::from)
}
fn num(s: &str) -> Option<f64> {
    s.trim().trim_end_matches(|c: char| c.is_alphabetic() || c == '/').trim().parse().ok()
}
fn button(ui: &mut egui::Ui, enabled: bool, text: &str) -> egui::Response {
    ui.add_enabled(enabled, egui::Button::new(text))
}
/// filled action button (Start green, STOP red)
fn filled(ui: &mut egui::Ui, enabled: bool, text: &str, fill: Color32, width: f32) -> egui::Response {
    let b = egui::Button::new(RichText::new(text).family(crate::widgets::bold_family()).color(if enabled { Color32::WHITE } else { theme::text_disabled() })).fill(if enabled { fill } else { theme::raised() }).min_size(egui::vec2(width, theme::CONTROL_HEIGHT));
    ui.add_enabled(enabled, b)
}

impl ControlApp {
    /// (screen units per inch, unit name)
    fn unit(&self) -> (f64, &'static str) {
        if self.cfg.mm { (MM, "mm") } else { (1.0, "in") }
    }
    fn set_mm(&mut self, mm: bool) {
        if self.cfg.mm == mm {
            return;
        }
        // the jog step goes to the same place in the other unit's row (0.1 in <-> 1 mm)
        let (from, to) = if mm { (STEPS_IN, STEPS_MM) } else { (STEPS_MM, STEPS_IN) };
        let shown = self.cfg.jog_step * self.unit().0;
        let i = (0..from.len()).min_by(|a, b| (from[*a] - shown).abs().total_cmp(&(from[*b] - shown).abs())).unwrap_or(2);
        self.cfg.mm = mm;
        self.cfg.jog_step = to[i] / self.unit().0;
        self.jog_feed = format!("{:.0}", self.cfg.jog_feed * self.unit().0);
        (self.settings, self.surfacing) = (None, None); // their boxes were filled in the other unit
        self.cfg.save();
    }

    pub fn new(cc: &eframe::CreationContext<'_>, file: Option<String>) -> Self {
        theme::init();
        theme::apply(&cc.egui_ctx);
        gcarve_ui::i18n::init(); // before the fonts, as in App::new: Control always came up in English
        crate::fonts::install(&cc.egui_ctx); // bold / mono families the screen uses (missing = panic at the first frame)
        gcarve_ui::fonts::fetch_cjk(&cc.egui_ctx);
        crate::icons::install(&cc.egui_ctx, crate::app_icons::RAW);
        let cfg = Settings::load();
        let mut link = Link::default();
        #[cfg(target_os = "macos")]
        gcarve_ui::macopen::set_waker(&cc.egui_ctx);
        #[cfg(not(target_arch = "wasm32"))]
        let mut from_queue = None;
        link.set_travel(Vec3 { x: cfg.travel[0], y: cfg.travel[1], z: cfg.travel[2] });
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(f) = &file {
            match std::fs::read_to_string(f) {
                Ok(t) => {
                    let name = std::path::Path::new(f).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    link.load_program(&name, &t);
                    from_queue = written(f).map(|t| (f.clone(), t));
                }
                Err(e) => link.last_error = crate::i18n::tf("Cannot read {f}: {e}", &[("f", &f), ("e", &e)]),
            }
        }
        #[cfg(target_arch = "wasm32")]
        let _ = file;
        let mut app = ControlApp {
            jog_feed: format!("{:.0}", cfg.jog_feed * if cfg.mm { MM } else { 1.0 }),
            port_text: cfg.port.to_string(),
            serial_ports: Link::serial_ports(),
            ports_at: 2.0,
            link,
            keeper: Keeper::new(),
            cfg,
            files: Files::default(),
            preview: Preview::default(),
            mdi: String::new(),
            queue: super::queue(),
            queue_scan: 0.0,
            start: None,
            settings: None,
            #[cfg(not(target_arch = "wasm32"))]
            from_queue,
            leave: None, may_close: false, surfacing: None, level_n: [3, 3], key_lists: [egui::Rect::NOTHING; 2], stop_rect: egui::Rect::NOTHING, list_clicked: None, console_scroll: 0.0,
            started_at: None,
            demo: None,
            shot_frame: 0,
            shot_ms: None,
        };
        #[cfg(target_arch = "wasm32")]
        if let Some((_, key)) = app.queue.first().cloned() {
            app.load_queued(&key); // just sent from the design tab
        }
        // dev hooks (Qt --dialog control-sim|control-start|control-run, + control-surface; GCARVE_SHOT_MS)
        #[cfg(not(target_arch = "wasm32"))]
        {
            app.shot_ms = std::env::var("GCARVE_SHOT_MS").ok().and_then(|v| v.parse().ok());
            match std::env::var("GCARVE_DIALOG").as_deref() {
                Ok("control-sim") => app.link.connect_sim(),
                Ok("control-start") => {
                    app.link.connect_sim();
                    app.open_start(None);
                }
                Ok("control-surface") => {
                    app.link.connect_sim();
                    app.surfacing = Some(surfacing_defaults(app.cfg.mm));
                }
                Ok("control-run") => {
                    app.link.connect_sim();
                    app.demo = Some((0, 0.0));
                }
                _ => {}
            }
        }
        app
    }

    fn load_queued(&mut self, key: &str) {
        match super::read_queued(key) {
            Some(t) => {
                let name = key.rsplit(['/', '\\']).next().unwrap_or(key).to_string();
                self.link.load_program(&name, &t);
                #[cfg(not(target_arch = "wasm32"))]
                {
                    self.from_queue = written(key).map(|t| (key.to_string(), t));
                }
            }
            None => self.link.last_error = crate::i18n::tf("Cannot read {f}", &[("f", &key)]),
        }
    }

    /// `from`: open with "Start from line" already on at that line (Resume from where it stopped)
    fn open_start(&mut self, from: Option<usize>) {
        let (errors, warnings) = self.link.start_check();
        let line = from.map_or_else(|| self.link.suggested_resume_line().to_string(), |n| n.to_string());
        self.start = Some(StartDialog { errors, warnings, ack: false, from_on: from.is_some(), from: line });
    }

    fn connect(&mut self) {
        self.link.set_travel(Vec3 { x: self.cfg.travel[0], y: self.cfg.travel[1], z: self.cfg.travel[2] });
        match self.cfg.transport {
            0 => self.link.connect_sim(),
            #[cfg(not(target_arch = "wasm32"))]
            1 => {
                self.cfg.port = self.port_text.trim().parse().unwrap_or(self.cfg.port);
                self.link.connect_tcp(&self.cfg.host.clone(), self.cfg.port);
            }
            #[cfg(target_arch = "wasm32")]
            1 => self.link.last_error = i18n::t("Network connections need the desktop app (browsers can't open TCP sockets)").into(),
            _ => self.link.connect_serial(&self.cfg.serial_port.clone(), self.cfg.baud),
        }
        self.cfg.save();
    }

    /// --dialog control-run: home, jog over the board, zero, start (screenshots / smoke test of the whole flow)
    fn demo_step(&mut self, now: f64) {
        let Some((step, last)) = self.demo else { return };
        if now - last < 0.25 || (step > 0 && !self.link.idle()) {
            return; // each step waits for the machine
        }
        match step {
            0 => self.link.home(),
            2 => self.link.jog(10.0, 10.0, -3.0, 3000.0),
            4 => self.link.zero_axes("XYZ"),
            5 => self.link.jog(0.0, 0.0, 1.0, 3000.0),
            7 => {
                self.link.start(1);
                self.demo = None;
                return;
            }
            _ => {}
        }
        self.demo = Some((step + 1, now));
    }

    /// The arrow and Page keys are not for jogging now: a text box, dialog or menu has them, or the pointer is over
    /// (or the last click was in) the console or the file list.
    fn keys_taken(&self, ctx: &egui::Context) -> bool {
        let over = ctx.pointer_hover_pos().is_some_and(|p| self.key_lists.iter().any(|r| r.contains(p)));
        over || self.list_clicked.is_some() || ctx.egui_wants_keyboard_input() || self.start.is_some() || self.settings.is_some() || self.surfacing.is_some() || egui::Popup::is_any_open(ctx)
    }

    fn keys(&mut self, ctx: &egui::Context) {
        if let Some(p) = ctx.input(|i| i.pointer.any_pressed().then(|| i.pointer.interact_pos()).flatten()) {
            self.list_clicked = self.key_lists.iter().position(|r| r.contains(p));
        }
        if ctx.egui_wants_keyboard_input() {
            // typing a command: Esc still stops a machine that moves (it only left the box)
            if self.link.connected() && (self.link.streaming || !(self.link.idle() || self.link.alarm())) && ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
                self.link.stop();
            }
            return;
        }
        // reading the console: the keys scroll it (repeats too), connected or not
        let console = self.key_lists[0];
        if ctx.pointer_hover_pos().is_some_and(|p| console.contains(p)) || self.list_clicked == Some(0) {
            let n = |k| ctx.input(|i| i.num_presses(k)) as f32;
            let page = (console.height() - 60.0).max(40.0);
            self.console_scroll = 40.0 * (n(egui::Key::ArrowUp) - n(egui::Key::ArrowDown)) + page * (n(egui::Key::PageUp) - n(egui::Key::PageDown));
        }
        if !self.link.connected() {
            return;
        }
        let (s, f) = (self.cfg.jog_step, self.cfg.jog_feed);
        // first press only: key_pressed also fires on auto-repeat (~30 a second), which queued jog after jog while a
        // key was held and kept the machine moving after it was let go
        let pressed = ctx.input(|i| {
            [egui::Key::Escape, egui::Key::Space, egui::Key::ArrowLeft, egui::Key::ArrowRight, egui::Key::ArrowUp, egui::Key::ArrowDown, egui::Key::PageUp, egui::Key::PageDown]
                .map(|k| i.events.iter().any(|e| matches!(e, egui::Event::Key { key, pressed: true, repeat: false, .. } if *key == k)))
        });
        if pressed[0] {
            self.link.stop();
            return;
        }
        if pressed[1] && (self.link.streaming || self.link.held()) {
            if self.link.held() { self.link.resume() } else { self.link.pause() }
            return;
        }
        if !self.cfg.key_jog || self.keys_taken(ctx) {
            return;
        }
        let jogs = [(-s, 0.0, 0.0), (s, 0.0, 0.0), (0.0, s, 0.0), (0.0, -s, 0.0), (0.0, 0.0, s), (0.0, 0.0, -s)];
        for (k, (dx, dy, dz)) in jogs.into_iter().enumerate() {
            if pressed[k + 2] {
                self.link.jog(dx, dy, dz, f);
            }
        }
    }

    fn header(&mut self, ui: &mut egui::Ui) {
        let connected = self.link.connected();
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            ui.label(RichText::new(i18n::t("GCarve Control")).family(crate::widgets::bold_family()).size(15.0));
            theme::vsep(ui, 24.0);
            let n = if Link::has_serial() { 3 } else { 2 };
            ui.add_enabled_ui(!connected, |ui| {
                crate::widgets::combo_box("transport").width(170.0).selected_text(crate::i18n::t(TRANSPORTS[self.cfg.transport.min(n - 1)])).show_ui(ui, |ui| {
                    for (i, t) in TRANSPORTS.iter().enumerate().take(n) {
                        if ui.selectable_value(&mut self.cfg.transport, i, crate::i18n::t(t)).clicked() && i == 2 {
                            self.serial_ports = Link::serial_ports();
                        }
                    }
                });
                if self.cfg.transport == 1 {
                    ui.add(crate::widgets::field(&mut self.cfg.host).hint_text(i18n::t("controller IP")).desired_width(140.0));
                    ui.add(crate::widgets::field(&mut self.port_text).desired_width(60.0));
                }
                if self.cfg.transport == 2 && !cfg!(target_arch = "wasm32") {
                    // looked up again while it waits: a machine plugged in after the start never showed
                    let now = ui.input(|i| i.time);
                    if !connected && now >= self.ports_at {
                        self.ports_at = now + 2.0;
                        self.serial_ports = Link::serial_ports();
                        ui.ctx().request_repaint_after(std::time::Duration::from_secs(2));
                    }
                    if self.serial_ports.is_empty() && !connected {
                        ui.label(RichText::new(i18n::t("No machine found on USB: plug it in and switch it on")).color(theme::warning()));
                    }
                    crate::widgets::combo_box("serial").width(240.0).selected_text(self.cfg.serial_port.clone()).show_ui(ui, |ui| {
                        for p in &self.serial_ports {
                            ui.selectable_value(&mut self.cfg.serial_port, p.clone(), p);
                        }
                    });
                }
                if self.cfg.transport == 2 {
                    crate::widgets::combo_box("baud").width(100.0).selected_text(self.cfg.baud.to_string()).show_ui(ui, |ui| {
                        for b in [115200, 250000, 230400, 57600] {
                            ui.selectable_value(&mut self.cfg.baud, b, b.to_string());
                        }
                    });
                }
            });
            if self.cfg.transport == 2 && cfg!(target_arch = "wasm32") && !connected {
                dim(ui, i18n::t("Connect, then pick the machine in the browser's list"));
            }
            if button(ui, !self.link.streaming && !self.link.stopping(), if connected { i18n::t("Disconnect") } else { i18n::t("Connect") }).clicked() {
                if !connected { self.connect() } else if self.link.active() { self.leave_after_stop(false) } else { self.link.disconnect() }
            }
            if IconButton::new("board").tip(i18n::t("Machine settings (travel, touch plate, warm-up)")).show(ui).clicked() {
                let k = self.unit().0; // the first seven are lengths or feeds
                let c = &self.cfg;
                self.settings = Some([c.travel[0] * k, c.travel[1] * k, c.travel[2] * k, c.plate * k, c.probe_max * k, c.probe_feed * k, c.probe_lift * k, f64::from(c.warm_rpm), f64::from(c.warm_sec)].map(|v| format!("{}", (v * 1000.0).round() / 1000.0)));
            }
            // state pill
            let state = self.link.state().to_string();
            let col = state_color(&state);
            let g = ui.painter().layout_no_wrap(state, egui::FontId::proportional(theme::FONT_SIZE), col);
            let (r, _) = ui.allocate_exact_size(egui::vec2(g.size().x + 24.0, 24.0), egui::Sense::hover());
            ui.painter().rect(r, 10.0, if theme::is_light() { Color32::TRANSPARENT } else { Color32::from_black_alpha(64) }, egui::Stroke::new(1.0, col), egui::StrokeKind::Inside);
            ui.painter().galley(r.center() - g.size() / 2.0, g, col);
            dim(ui, self.link.transport());
            if connected && self.cfg.key_jog {
                ui.label(RichText::new(i18n::t("Keyboard jogging is on")).family(crate::widgets::bold_family()).color(theme::warning()));
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                // always reachable; the machine's own E-stop is still the real one
                let stop = filled(ui, connected, "STOP", STOP_RED, 110.0).tip(i18n::t("Feed hold + reset: motion and spindle stop. Use the machine's E-stop for emergencies."));
                self.stop_rect = stop.rect;
                if stop.clicked() {
                    self.link.stop();
                }
                if !self.link.last_error.is_empty() {
                    ui.add(egui::Label::new(RichText::new(&self.link.last_error).color(theme::danger())).truncate()).tip(&self.link.last_error);
                }
            });
        });
    }

    fn left(&mut self, ui: &mut egui::Ui) {
        let ((k, un), mm) = (self.unit(), self.cfg.mm);
        let taken = self.keys_taken(ui.ctx());
        ui.spacing_mut().item_spacing.y = 10.0;
        let mut pick = None;
        ui.horizontal(|ui| {
            section(ui, if mm { i18n::t("POSITION (work, mm)") } else { i18n::t("POSITION (work, in)") });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                for (name, to) in [("mm", true), ("in", false)] {
                    if ui.add(egui::Button::new(RichText::new(name).size(11.0)).selected(mm == to)).tip(i18n::t("Show positions, jog steps and feeds in this unit. The program's own units are not changed.")).clicked() {
                        pick = Some(to);
                    }
                }
            });
        });
        if let Some(to) = pick {
            self.set_mm(to); // the rest of this frame still draws in the old unit
        }
        let l = &mut self.link;
        let (idle, free) = (l.idle(), !l.streaming || l.tool_wait().is_some()); // a tool change frees jog / zero / probe
        let (w, m) = (l.st.wpos(), l.st.mpos);
        for (i, a) in ["X", "Y", "Z"].into_iter().enumerate() {
            ui.horizontal(|ui| {
                ui.add_sized([22.0, 30.0], egui::Label::new(RichText::new(a).size(22.0).family(crate::widgets::bold_family()).color(theme::ink(AXIS[i]))));
                ui.vertical(|ui| {
                    ui.set_width(104.0);
                    ui.spacing_mut().item_spacing.y = 0.0;
                    ui.label(RichText::new(fmt([w.x, w.y, w.z][i], mm)).monospace().size(24.0).color(theme::text()));
                    ui.add(egui::Label::new(RichText::new(format!("machine {}", fmt([m.x, m.y, m.z][i], mm))).monospace().size(11.0).color(theme::text_dim())).extend());
                });
                if button(ui, idle && free, i18n::t("Zero")).clicked() {
                    l.zero_axes(a);
                }
            });
        }
        ui.horizontal(|ui| {
            if button(ui, idle && free, i18n::t("Zero XY")).clicked() {
                l.zero_axes("XY");
            }
            if button(ui, idle && free, i18n::t("Zero XYZ")).clicked() {
                l.zero_axes("XYZ");
            }
        });
        ui.horizontal_wrapped(|ui| {
            if button(ui, l.connected() && free && (idle || l.alarm()), i18n::t("Home")).clicked() {
                l.home();
            }
            if button(ui, l.alarm() && free, i18n::t("Unlock")).tip(i18n::t("Clear the alarm without homing (position may be wrong)")).clicked() {
                l.unlock();
            }
            if button(ui, idle && free, i18n::t("Go to X0 Y0")).tip(i18n::t("Lifts to the top first, then moves to the work zero")).clicked() {
                l.go_to_work_zero();
            }
        });
        theme::hline(ui);
        section(ui, "JOG");
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            for shown in if mm { STEPS_MM } else { STEPS_IN } {
                let s = shown / k;
                let on = (self.cfg.jog_step - s).abs() < 1e-9;
                let b = egui::Button::new(RichText::new(format!("{shown}")).size(11.0)).selected(on).min_size(egui::vec2(52.0, 26.0));
                if ui.add(b).tip(format!("{shown} {un}")).clicked() {
                    self.cfg.jog_step = s;
                    self.cfg.save();
                }
            }
        });
        ui.horizontal(|ui| {
            ui.label(i18n::t("Jog feed"));
            if theme::unit_field(ui, &mut self.jog_feed, if mm { "mm/min" } else { "in/min" }, 110.0).lost_focus() {
                if let Some(v) = num(&self.jog_feed).filter(|v| *v > 0.0) {
                    self.cfg.jog_feed = v / k;
                    self.cfg.save();
                }
                self.jog_feed = format!("{:.0}", self.cfg.jog_feed * k);
            }
        });
        let jog_ok = (idle || l.state() == "Jog") && free;
        let (s, f) = (self.cfg.jog_step, self.cfg.jog_feed);
        ui.add_enabled_ui(jog_ok, |ui| {
            egui::Grid::new("jog").spacing([4.0, 4.0]).show(ui, |ui| {
                let cell = egui::vec2(56.0, 30.0);
                let b = |ui: &mut egui::Ui, t: &str| ui.add(egui::Button::new(t).min_size(cell)).clicked();
                let gap = |ui: &mut egui::Ui| ui.allocate_exact_size(cell, egui::Sense::hover());
                gap(ui);
                if b(ui, "Y+") { l.jog(0.0, s, 0.0, f) }
                gap(ui);
                if b(ui, "Z+") { l.jog(0.0, 0.0, s, f) }
                ui.end_row();
                if b(ui, "X−") { l.jog(-s, 0.0, 0.0, f) }
                if ui.add(egui::Button::new("■").min_size(cell)).tip(i18n::t("Cancel jog")).clicked() { l.jog_stop() }
                if b(ui, "X+") { l.jog(s, 0.0, 0.0, f) }
                gap(ui);
                ui.end_row();
                gap(ui);
                if b(ui, "Y−") { l.jog(0.0, -s, 0.0, f) }
                gap(ui);
                if b(ui, "Z−") { l.jog(0.0, 0.0, -s, f) }
                ui.end_row();
            });
        });
        if crate::widgets::switch(ui, &mut self.cfg.key_jog, i18n::t("Keyboard jogging")).tip(i18n::t("On: the arrow and Page Up / Down keys move the machine. They never do while you type, while a dialog is open, or while the pointer is over the console or a list.")).changed() {
            self.cfg.save();
        }
        small_wrap(ui, match (self.cfg.key_jog, taken) {
            (true, true) => i18n::t("Paused: the console, a list or a dialog has the keys. Click here to jog again."),
            (true, false) => i18n::t("Keys: arrows = X/Y, Page Up/Down = Z · Space = hold/resume · Esc = stop"),
            _ => i18n::t("Keys: Space = hold/resume · Esc = stop"),
        });
        theme::hline(ui);
        section(ui, crate::i18n::t("TOUCH PLATE"));
        small_wrap(ui, i18n::t("Put the plate under the bit, clip the lead on the bit, then probe. Z zero = the plate's underside (board top or spoilboard)."));
        ui.horizontal(|ui| {
            if button(ui, idle && free && !l.probing, if l.probing { i18n::t("Probing…") } else { i18n::t("Probe Z") }).clicked() {
                l.probe_z(self.cfg.plate, self.cfg.probe_max, self.cfg.probe_feed, self.cfg.probe_lift);
            }
            dim(ui, format!("plate {:.3} {un}", self.cfg.plate * k));
        });
        theme::hline(ui);
        section(ui, crate::i18n::t("FOLLOW THE SURFACE"));
        small_wrap(ui, i18n::t("For engraving and V-carving on a board that isn't flat: probe a grid over the job's cuts, and the program follows the surface so the depth stays even. Set Z zero on the surface first; the board must be probe-able (a touch probe, or foil and a clip)."));
        ui.horizontal(|ui| {
            ui.add(crate::widgets::SpinBox::new(&mut self.level_n[0], 2..=15).width(70.0)).tip(i18n::t("Probe points across (X)"));
            ui.label("×");
            ui.add(crate::widgets::SpinBox::new(&mut self.level_n[1], 2..=15).width(70.0)).tip(i18n::t("Probe points up (Y)"));
        });
        ui.horizontal(|ui| {
            match l.leveling() {
                Some((done, of)) => {
                    if button(ui, true, i18n::t("Cancel probing")).clicked() {
                        l.level_cancel();
                    }
                    dim(ui, format!("{done} / {of}"));
                }
                None => {
                    if button(ui, idle && free && !l.probing && !l.streaming, i18n::t("Probe the surface")).tip(i18n::t("Probes the grid over the loaded program's cuts: lifts between points, then looks down for the surface at each")).clicked() {
                        l.probe_grid(self.level_n[0] as usize, self.level_n[1] as usize, self.cfg.probe_lift.max(0.1), self.cfg.probe_max, self.cfg.probe_feed);
                    }
                    if l.height_map.is_some() && button(ui, !l.streaming, i18n::t("Forget")).clicked() {
                        l.height_map = None;
                    }
                }
            }
        });
        match l.height_map.as_ref().map(|m| (m.nx, m.ny, m.range())) {
            Some((nx, ny, range)) => {
                dim(ui, format!("{nx} × {ny} points, {:.3} {un} between the highest and the lowest", range * k));
                ui.add_enabled(!l.streaming, crate::widgets::CheckBox::new(&mut l.level_on, i18n::t("Follow the surface when the program runs")));
            }
            None => l.level_on = false,
        }
        theme::hline(ui);
        ui.horizontal_wrapped(|ui| {
            if button(ui, idle && free, i18n::t("Park")).tip(i18n::t("Lift to the top, then to the back-left corner")).clicked() {
                l.park();
            }
            if button(ui, idle && free, "Warm up").tip(format!("{} RPM for {} s, then off", self.cfg.warm_rpm, self.cfg.warm_sec)).clicked() {
                l.spindle_warmup(self.cfg.warm_rpm, self.cfg.warm_sec);
            }
            let on = l.st.rpm > 0.0;
            if button(ui, idle && free, if on { i18n::t("Spindle off") } else { i18n::t("Spindle on") }).clicked() {
                l.spindle(!on, self.cfg.warm_rpm);
            }
        });
    }

    fn right(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, now: f64) {
        ui.spacing_mut().item_spacing.y = 8.0;
        section(ui, "PROGRAM");
        let free = !self.link.streaming;
        ui.horizontal(|ui| {
            if button(ui, free, i18n::t("Open…")).clicked() {
                self.files.pick_into(ctx, i18n::t("G-code"), &["nc", "gcode", "ngc", "tap", "txt"], "gcode");
            }
            let name = if self.link.program_name.is_empty() { i18n::t("No program").to_string() } else { self.link.program_name.clone() };
            ui.add(egui::Label::new(name).truncate());
        });
        if button(ui, free, i18n::t("Surface the spoilboard…")).on_hover_text(i18n::t("Makes a flattening program for the area you give: zero X/Y at its corner and Z on the spoilboard top first")).clicked() {
            self.surfacing = Some(surfacing_defaults(self.cfg.mm));
        }
        self.key_lists[1] = egui::Rect::NOTHING;
        if !self.queue.is_empty() {
            ui.label(RichText::new(i18n::t("From GCarve")).size(11.0).color(theme::text_dim()));
            let mut pick = None;
            let list = egui::ScrollArea::vertical().id_salt("queue").max_height(120.0).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                for (name, key) in &self.queue {
                    if ui.add_enabled(free, egui::Button::new(name).frame(false).min_size(egui::vec2(ui.available_width(), 28.0))).clicked() {
                        pick = Some(key.clone());
                    }
                }
            });
            self.key_lists[1] = list.inner_rect;
            if let Some(k) = pick {
                self.load_queued(&k);
            }
        }
        let p = &self.link.program;
        if !p.lines.is_empty() {
            let has = p.min.x < 1e299;
            let (k, un) = self.unit();
            let r = |a: f64, b: f64| if has { format!("{:.3} … {:.3} {un}", a * k, b * k) } else { "0.000 … 0.000".into() };
            let row_h = std::mem::replace(&mut ui.spacing_mut().interact_size.y, 16.0); // label rows, like the Qt GridLayout
            egui::Grid::new("info").spacing([10.0, 2.0]).show(ui, |ui| {
                for (k, v) in [(crate::i18n::t("Lines"), p.lines.len().to_string()), (crate::i18n::t("Est. time"), format!("{:.1} min", p.minutes)), (crate::i18n::t("X range"), r(p.min.x, p.max.x)), (crate::i18n::t("Y range"), r(p.min.y, p.max.y)), (crate::i18n::t("Z range"), r(p.min.z, p.max.z))] {
                    dim(ui, k);
                    ui.label(v);
                    ui.end_row();
                }
                dim(ui, i18n::t("Spindle off at end"));
                let (t, col) = if p.spindle_off_at_end { ("yes", theme::text()) } else { (i18n::t("no (M5 is added)"), theme::warning()) };
                // wraps in what the panel has left: a long translation pushed the whole panel wider
                ui.scope(|ui| {
                    ui.set_max_width(124.0);
                    ui.add(egui::Label::new(RichText::new(t).color(col)).wrap());
                });
                ui.end_row();
            });
            ui.spacing_mut().interact_size.y = row_h;
            for e in p.errors.iter().take(5) {
                ui.add(egui::Label::new(RichText::new(format!("⚠ {e}")).size(11.0).color(theme::danger())).wrap());
            }
        }
        if self.link.streaming || self.link.progress() > 0.0 {
            ui.add(egui::ProgressBar::new(self.link.progress() as f32).desired_height(8.0));
        }
        if self.link.streaming {
            let secs = (now - self.started_at.unwrap_or(now)).max(0.0) as u64;
            dim(ui, crate::i18n::tf("Line {line} of {lines} · about {left} min left · {elapsed} elapsed", &[("line", &self.link.progress_line()), ("lines", &p.lines.len()), ("left", &self.link.minutes_left().ceil()), ("elapsed", &format!("{}:{:02}", secs / 60, secs % 60))]));
        }
        // a program waiting at a tool change (M6): what to put in, then carry on
        if let Some(bit) = self.link.tool_wait() {
            egui::Frame::new().fill(theme::warning().gamma_multiply(0.18)).stroke(egui::Stroke::new(1.0, theme::warning())).corner_radius(6).inner_margin(10).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new(i18n::t("Tool change")).family(crate::widgets::bold_family()).color(theme::warning()));
                ui.add(egui::Label::new(RichText::new(crate::i18n::tf("Put in {bit}.", &[("bit", &bit)])).size(14.0)).wrap());
                small_wrap(ui, i18n::t("The spindle is off. Change the bit, touch off Z again (Probe Z or zero Z by hand: the new bit is a different length), then Continue."));
                ui.horizontal(|ui| {
                    if filled(ui, self.link.idle() && !self.link.probing, i18n::t("Continue"), OK_GREEN, 110.0).clicked() {
                        self.link.continue_after_tool();
                    }
                    if ui.button(i18n::t("Stop the job")).clicked() {
                        self.link.stop();
                    }
                });
            });
        }
        // one run spot: Start turns into Stop while a job runs, Hold / Resume beside it
        let hold = self.link.held();
        ui.horizontal(|ui| {
            if self.link.streaming || hold {
                if filled(ui, self.link.connected(), i18n::t("Stop"), STOP_RED, 90.0).tip(i18n::t("Feed hold + reset: motion and spindle stop. Use the machine's E-stop for emergencies.")).clicked() {
                    self.link.stop();
                }
            } else if filled(ui, self.link.connected() && free && !self.link.program_name.is_empty(), i18n::t("Start"), OK_GREEN, 90.0).clicked() {
                self.open_start(None);
            }
            if ui.add_enabled(self.link.connected() && (self.link.streaming || hold), egui::Button::new(if hold { i18n::t("Resume") } else { i18n::t("Hold") }).min_size(egui::vec2(90.0, 0.0))).clicked() {
                if hold { self.link.resume() } else { self.link.pause() }
            }
        });
        if let (Some(n), false) = (self.link.stopped_line, self.link.streaming || hold) {
            ui.horizontal(|ui| {
                if filled(ui, self.link.connected() && free, &crate::i18n::tf("Resume from line {n}", &[("n", &n)]), theme::accent(), 90.0).tip(i18n::t("Starts again a little before where the job was stopped: the machine lifts, starts the spindle, moves over that point and feeds down slowly.")).clicked() {
                    self.open_start(Some(n));
                }
                small_wrap(ui, i18n::t("Stopped partway. Check the zero and the bit first."));
            });
        }
        let c = self.link.connected();
        if ui.add_enabled(c && free && !self.link.program.motions.is_empty(), egui::Button::new(i18n::t("Outline the job"))).on_hover_text(i18n::t("Traces the cut's outer box above the board, bit up and spindle off: check it fits before you start")).clicked() {
            self.link.outline();
        }
        section(ui, &crate::i18n::tf("FEED {f}% · RAPID {r}% · SPINDLE {s}%", &[("f", &self.link.st.feed_ov), ("r", &self.link.st.rapid_ov), ("s", &self.link.st.spindle_ov)]));
        let row = |ui: &mut egui::Ui, name: &str| {
            ui.add_sized([56.0, 20.0], egui::Label::new(RichText::new(name).size(11.0).color(theme::text_dim())));
        };
        ui.horizontal(|ui| {
            row(ui, i18n::t("Feed"));
            for (t, s) in [("−10%", -1), ("100%", 0), ("+10%", 1)] {
                if button(ui, c, t).clicked() {
                    self.link.override_feed(s);
                }
            }
        });
        ui.horizontal(|ui| {
            row(ui, i18n::t("Rapid"));
            for p in [25, 50, 100] {
                if button(ui, c, &format!("{p}%")).clicked() {
                    self.link.override_rapid(p);
                }
            }
        });
        ui.horizontal(|ui| {
            row(ui, i18n::t("Spindle"));
            for (t, s) in [("−10%", -1), ("100%", 0), ("+10%", 1)] {
                if button(ui, c, t).clicked() {
                    self.link.override_spindle(s);
                }
            }
        });
        let (k, _) = self.unit();
        let line = if self.cfg.mm { "Feed {f} mm/min · Spindle {s} RPM" } else { "Feed {f} in/min · Spindle {s} RPM" }; // i18n
        dim(ui, crate::i18n::tf(line, &[("f", &format!("{:.0}", self.link.st.feed * k)), ("s", &format!("{:.0}", self.link.st.rpm))]));
    }

    fn console(&mut self, ui: &mut egui::Ui, most: f32) {
        let panel = ui.max_rect().expand(6.0); // margin included
        self.key_lists[0] = panel;
        // the top edge drags (our own handle: egui's resizable panels follow their content's height)
        let edge = ui.interact(egui::Rect::from_min_size(panel.min, egui::vec2(panel.width(), 7.0)), egui::Id::new("console-edge"), egui::Sense::click_and_drag());
        if edge.hovered() || edge.dragged() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeVertical);
            ui.painter().hline(panel.x_range(), panel.top() + 1.0, egui::Stroke::new(2.0, theme::accent()));
        }
        if edge.dragged() {
            self.cfg.console_h = (self.cfg.console_h.clamp(100.0, most) - edge.drag_delta().y).clamp(100.0, most);
        }
        if edge.double_clicked() {
            self.cfg.console_h = super::CONSOLE_H;
        }
        if edge.drag_stopped() || edge.double_clicked() {
            self.cfg.save();
        }
        edge.on_hover_text(i18n::t("Drag to make the console taller or shorter. Double-click for the usual height."));
        let h = ui.available_height() - theme::CONTROL_HEIGHT - 4.0;
        let by = std::mem::take(&mut self.console_scroll);
        egui::ScrollArea::vertical().id_salt("log").max_height(h).min_scrolled_height(h).auto_shrink([false, false]).stick_to_bottom(true).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            if by != 0.0 {
                ui.scroll_with_delta(egui::vec2(0.0, by));
            }
            for l in &self.link.log {
                let bad = l.starts_with("ALARM") || l.starts_with("error");
                ui.label(RichText::new(l).monospace().size(11.0).color(if bad { theme::danger() } else { theme::text_dim() }));
            }
        });
        let ok = self.link.connected() && !self.link.streaming;
        let r = ui.add_enabled(ok, crate::widgets::field(&mut self.mdi).hint_text(i18n::t("Send a command (MDI), e.g. G0 X0 Y0 — Enter to send")).desired_width(f32::INFINITY));
        if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
            let cmd = std::mem::take(&mut self.mdi);
            self.link.send_command(&cmd);
            r.request_focus();
        }
    }

    fn surfacing_ui(&mut self, ctx: &egui::Context) {
        let (k, un) = self.unit();
        let feed = if self.cfg.mm { "mm/min" } else { "in/min" };
        let Some(buf) = &mut self.surfacing else { return };
        let (mut ok, mut close) = (false, false);
        crate::widgets::Dialog::new(i18n::t("Surface the spoilboard")).show(ctx, |ui| {
            small_wrap(ui, i18n::t("Flattens the area from the work zero: set X/Y zero at its front-left corner and Z zero on the spoilboard top. The bit's center goes to every edge, so the whole area is cut."));
            egui::Grid::new("surfacing").num_columns(2).spacing([14.0, 6.0]).show(ui, |ui| {
                for (i, (label, unit)) in [(i18n::t("Width (X)"), un), (i18n::t("Length (Y)"), un), (i18n::t("Bit diameter"), un), (i18n::t("Stepover"), "%"), (i18n::t("Depth per pass"), un), (i18n::t("Passes"), ""), (i18n::t("Feed"), feed), (i18n::t("Spindle"), "rpm")].into_iter().enumerate() {
                    ui.label(label);
                    crate::widgets::unit_number(ui, &mut buf[i], unit, 120.0, |t| num(t).is_some());
                    ui.end_row();
                }
            });
            (ok, close) = crate::widgets::ok_cancel(ui);
        });
        if ok {
            // every box is needed: an empty spindle box was "M3 S0" (cutting with the spindle off), an empty
            // stepover the smallest one
            // the program is written in inches: sizes, depth and feed come out of the screen's unit
            let v: Vec<f64> = buf.iter().enumerate().map(|(i, s)| num(s).unwrap_or(0.0) / if [0, 1, 2, 4, 6].contains(&i) { k } else { 1.0 }).collect();
            if v[0] <= 0.0 || v[1] <= 0.0 || v[2] <= 0.0 || v[3] <= 0.0 || v[4] <= 0.0 || v[6] <= 0.0 || v[7] <= 0.0 {
                self.link.last_error = i18n::t("Surfacing: width, length, bit, stepover, depth, feed and spindle speed must be above zero").into();
            } else {
                let g = gcarve_core::grbl::surfacing_program(v[0], v[1], v[2], v[3] / 100.0, v[4], v[5].max(1.0) as u32, v[6], v[7]);
                self.link.load_program(i18n::t("Spoilboard surfacing.nc"), &g);
                #[cfg(not(target_arch = "wasm32"))]
                {
                    self.from_queue = None;
                }
            }
        }
        if ok || close {
            self.surfacing = None;
        }
    }

    fn settings_ui(&mut self, ctx: &egui::Context) {
        let ((k, un), mm) = (self.unit(), self.cfg.mm);
        let feed = if mm { "mm/min" } else { "in/min" };
        let Some(buf) = &mut self.settings else { return };
        let mut close = false;
        let mut ok = false;
        crate::widgets::Dialog::new(i18n::t("Machine settings")).show(ctx, |ui| {
            egui::Grid::new("machine-settings").num_columns(2).spacing([14.0, 6.0]).show(ui, |ui| {
                let rows: [(Option<&str>, &str, &str); 9] = [
                    (Some(if mm { i18n::t("Travel X / Y / Z (mm)") } else { i18n::t("Travel X / Y / Z (in)") }), "X", un),
                    (None, "Y", un),
                    (None, i18n::t("Z (down from the top)"), un),
                    (Some(i18n::t("Touch plate")), i18n::t("Plate thickness"), un),
                    (None, i18n::t("Max probe travel"), un),
                    (None, i18n::t("Probe feed"), feed),
                    (None, i18n::t("Lift after touch"), un),
                    (Some(i18n::t("Spindle warm-up")), "RPM", "rpm"),
                    (None, i18n::t("Seconds"), "s"),
                ];
                for (i, (head, label, unit)) in rows.into_iter().enumerate() {
                    if let Some(h) = head {
                        ui.label(RichText::new(h).font(crate::widgets::bold(theme::FONT_SIZE)));
                        ui.end_row();
                    }
                    ui.label(label);
                    crate::widgets::unit_number(ui, &mut buf[i], unit, 120.0, |t| num(t).is_some());
                    ui.end_row();
                }
            });
            (ok, close) = crate::widgets::ok_cancel(ui);
        });
        if ok {
            let v: Vec<Option<f64>> = buf.iter().enumerate().map(|(i, s)| num(s).map(|x| if i < 7 { x / k } else { x })).collect();
            let c = &mut self.cfg;
            let set = |dst: &mut f64, i: usize| {
                if let Some(x) = v[i].filter(|x| *x >= 0.0) {
                    *dst = x;
                }
            };
            for i in 0..3 {
                set(&mut c.travel[i], i);
            }
            set(&mut c.plate, 3);
            set(&mut c.probe_max, 4);
            set(&mut c.probe_feed, 5);
            set(&mut c.probe_lift, 6);
            if let Some(x) = v[7] {
                c.warm_rpm = x as i32;
            }
            if let Some(x) = v[8] {
                c.warm_sec = x as i32;
            }
            c.save();
            self.link.set_travel(Vec3 { x: c.travel[0], y: c.travel[1], z: c.travel[2] });
        }
        if ok || close {
            self.settings = None;
        }
    }

    fn start_ui(&mut self, ctx: &egui::Context) {
        let Some(d) = &mut self.start else { return };
        let lines = self.link.program.lines.len();
        let mut go = None;
        let mut cancel = false;
        crate::widgets::Dialog::new(i18n::t("Start program")).width(480.0).show(ctx, |ui| {
            ui.spacing_mut().item_spacing.y = 8.0;
            let wrap = |ui: &mut egui::Ui, t: RichText| {
                ui.add(egui::Label::new(t).wrap());
            };
            if !d.errors.is_empty() {
                ui.label(RichText::new(i18n::t("Can't start:")).color(theme::danger()).font(crate::widgets::bold(theme::FONT_SIZE)));
                for e in &d.errors {
                    wrap(ui, RichText::new(format!("• {e}")).color(theme::danger()));
                }
            } else {
                if !d.warnings.is_empty() {
                    ui.label(RichText::new(i18n::t("Check before starting:")).color(theme::warning()).font(crate::widgets::bold(theme::FONT_SIZE)));
                    for w in &d.warnings {
                        wrap(ui, RichText::new(format!("• {w}")));
                    }
                }
                wrap(ui, RichText::new(i18n::t("The spindle will start and the machine will move. Bit in, Z zero set, material held down, hands and tools clear of the machine.")));
                ui.horizontal(|ui| {
                    theme::checkbox(ui, &mut d.from_on, i18n::t("Start from line"));
                    ui.add_enabled_ui(d.from_on, |ui| crate::widgets::number_field(ui, &mut d.from, 90.0, "", |t| t.parse::<usize>().is_ok_and(|n| n >= 1 && n <= lines)));
                    dim(ui, format!("of {lines}"));
                });
                if d.from_on {
                    if let Some(bit) = d.from.trim().parse::<usize>().ok().and_then(|n| self.link.bit_for_line(n.saturating_sub(1))) {
                        wrap(ui, RichText::new(crate::i18n::tf("From this line on the program expects this bit: {bit}", &[("bit", &bit)])).color(theme::warning()).font(crate::widgets::bold(theme::FONT_SIZE)));
                    }
                    wrap(ui, RichText::new(i18n::t("Resume: the machine lifts to the top, starts the spindle, moves over the restart point and feeds down slowly. Check the zero is unchanged and the bit is the same one.")).color(theme::warning()));
                }
                theme::checkbox(ui, &mut d.ack, i18n::t("I checked all of this"));
            }
            ui.add_space(20.0);
            crate::widgets::right(ui, 84.0 * 2.0 + 8.0, |ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                // a line that can't be read never falls back to "from the start": Start waits for a real line number
                let from = if d.from_on { d.from.trim().parse::<usize>().ok().filter(|n| *n >= 1 && *n <= lines) } else { Some(1) };
                if ui.add_enabled(d.errors.is_empty() && d.ack && from.is_some(), crate::widgets::Button::new(i18n::t("Start")).primary(true).min_width(84.0)).clicked() {
                    go = from;
                }
                cancel = ui.add(crate::widgets::Button::new(i18n::t("Cancel")).min_width(84.0)).clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape));
            });
        });
        if let Some(line) = go {
            self.link.start(line);
        }
        if go.is_some() || cancel {
            self.start = None;
        }
    }
}

impl eframe::App for ControlApp {
    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.keeper.take(&mut self.link);
            let t0 = self.keeper.t0;
            self.link.shut_down(|| t0.elapsed().as_secs_f64());
            self.link.disconnect(); // or the system waits for a port that takes nothing
            super::keep_awake(false);
            self.link.disconnect(); // or the system waits for a port that takes nothing
        }
        crate::app::end_process_on_mac();
    }
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.keeper.take(&mut self.link);
        #[cfg(not(target_arch = "wasm32"))]
        if let Err(e) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.frame(ui))) {
            // this program is about to end by a fault of its own: not without stopping the machine
            let t0 = self.keeper.t0;
            self.link.shut_down(|| t0.elapsed().as_secs_f64());
            self.link.disconnect();
            std::panic::resume_unwind(e);
        }
        #[cfg(target_arch = "wasm32")]
        self.frame(ui);
        self.keeper.give(&mut self.link);
    }
}

impl ControlApp {
    fn leave_after_stop(&mut self, close: bool) {
        if !self.link.stopping() {
            self.link.stop();
        }
        self.leave = Some(close);
    }
    /// The loaded program was sent from GCarve once more: the old one used to stay, under the same
    /// name (review 2026-12-30). Not while a job runs or waits; the next look after it does it.
    #[cfg(not(target_arch = "wasm32"))]
    fn sent_again(&mut self) {
        if self.link.streaming || self.link.hold() {
            return;
        }
        let Some((key, at)) = self.from_queue.clone() else { return };
        if written(&key).is_some_and(|t| t != at) {
            self.start = None; // its line numbers and checks were the old file's
            self.load_queued(&key);
            self.link.note(i18n::t("A newer version of this file was sent from GCarve: it is loaded now."));
        }
    }
    fn frame(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let now = ctx.input(|i| i.time);
        let was_streaming = self.link.streaming;
        self.link.update(self.keeper.now());
        self.demo_step(now);
        // the close button is easily hit: like Disconnect, it doesn't work while a job runs
        if (self.link.streaming || self.link.stopping()) && ctx.input(|i| i.viewport().close_requested()) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            if self.link.streaming {
                self.link.last_error = i18n::t("A job is running: press Stop first, then close the window").into();
            }
        }
        // a spindle switched on by hand, a jog, homing: stopped first, and the window waits for the machine's sign
        if !self.link.streaming && !self.may_close && (self.link.active() || self.leave.is_some()) && ctx.input(|i| i.viewport().close_requested()) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.leave_after_stop(true);
        }
        #[cfg(target_os = "macos")]
        {
            // Dock › Quit, log out, restart
            gcarve_ui::macopen::hold_quit(!self.may_close && (self.link.active() || self.leave.is_some()));
            if gcarve_ui::macopen::quit_asked() {
                if self.link.streaming {
                    self.link.last_error = i18n::t("A job is running: press Stop first, then close the window").into();
                } else {
                    self.leave_after_stop(true);
                }
            }
        }
        if self.leave.is_some() && !self.link.stopping() {
            let close = self.leave.take() == Some(true);
            self.link.spindle_seen_off();
            if self.link.stop_alert {
                self.may_close = true; // no answer: the red bar says so, and the next try goes through
            } else if close {
                self.may_close = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            } else {
                self.link.disconnect();
            }
        }
        #[cfg(target_arch = "wasm32")]
        gcarve_ui::recover::set_dirty(self.link.active()); // the page asks before a reload or a close
        if self.link.connected() || self.demo.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_millis(20));
        }
        if self.link.streaming && (!was_streaming || self.started_at.is_none()) {
            self.started_at = Some(now);
        }
        if now - self.queue_scan > 1.0 {
            // files sent from GCarve appear while Control is open
            self.queue_scan = now;
            self.queue = super::queue();
            #[cfg(not(target_arch = "wasm32"))]
            self.sent_again();
            ctx.request_repaint_after(std::time::Duration::from_secs(1));
        }
        let picked: Vec<_> = self.files.aux_rx.try_iter().map(|(_, n, b)| (n, b)).chain(self.files.poll(&ctx).into_iter().map(|p| (p.name, p.bytes))).collect();
        for (name, bytes) in picked {
            self.link.load_program(&name, &String::from_utf8_lossy(&bytes));
            #[cfg(not(target_arch = "wasm32"))]
            {
                self.from_queue = None;
            }
        }
        self.keys(&ctx);
        #[cfg(all(feature = "screenshot", not(target_arch = "wasm32")))]
        {
            self.shot_frame += 1;
            let at: u64 = std::env::var("GCARVE_SHOT_FRAME").ok().and_then(|s| s.parse().ok()).unwrap_or(6);
            let frame = match self.shot_ms {
                Some(ms) if now * 1000.0 < ms => 0,
                Some(_) => {
                    self.shot_ms = None;
                    self.shot_frame = at;
                    at
                }
                None => self.shot_frame,
            };
            crate::shot::tick(&ctx, frame);
        }
        let title = if self.link.program_name.is_empty() { i18n::t("GCarve Control").to_string() } else { format!("GCarve Control — {}", self.link.program_name) };
        ctx.send_viewport_cmd(egui::ViewportCommand::Title(title));

        egui::Panel::top("control-header").exact_size(34.0).frame(egui::Frame::new().fill(theme::bg()).inner_margin(egui::Margin::symmetric(10, 0))).show(ui, |ui| self.header(ui));
        if self.link.stop_alert {
            egui::Panel::top("control-stop-alert").frame(egui::Frame::new().fill(STOP_RED).inner_margin(egui::Margin::symmetric(12, 10))).show(ui, |ui| {
                ui.horizontal(|ui| {
                    let text = i18n::t("Stop is not confirmed: the machine may still be moving and its spindle turning. Use the stop button on the machine itself NOW, or switch it off.");
                    let w = (ui.available_width() - 190.0).max(120.0);
                    ui.allocate_ui(egui::vec2(w, 0.0), |ui| ui.add(egui::Label::new(RichText::new(text).size(18.0).family(crate::widgets::bold_family()).color(Color32::WHITE)).wrap()));
                    if ui.add(crate::widgets::Button::new(i18n::t("It stands still")).min_width(130.0)).clicked() {
                        self.link.stop_alert = false;
                    }
                });
            });
        }
        if self.link.asleep && !self.link.stop_alert {
            egui::Panel::top("control-asleep").frame(egui::Frame::new().fill(Color32::from_rgb(0xf2, 0xb1, 0x34)).inner_margin(egui::Margin::symmetric(12, 10))).show(ui, |ui| {
                ui.add(egui::Label::new(RichText::new(i18n::t(super::link::SLEPT)).size(16.0).family(crate::widgets::bold_family()).color(Color32::BLACK)).wrap());
            });
        }
        egui::Panel::left("control-left").resizable(false).exact_size(300.0).frame(egui::Frame::new().fill(theme::panel()).inner_margin(12)).show(ui, |ui| {
            egui::ScrollArea::vertical().id_salt("left").show(ui, |ui| self.left(ui));
        });
        egui::Panel::right("control-right").resizable(false).exact_size(320.0).frame(egui::Frame::new().fill(theme::panel()).inner_margin(12)).show(ui, |ui| self.right(ui, &ctx, now));
        egui::CentralPanel::default().frame(egui::Frame::new()).show(ui, |ui| {
            // the preview keeps at least 160 px, whatever height was saved in a bigger window
            let most = (ui.available_height() - 160.0).max(100.0);
            egui::Panel::bottom("control-console").resizable(false).exact_size(self.cfg.console_h.clamp(100.0, most)).frame(egui::Frame::new().fill(theme::panel()).inner_margin(6)).show(ui, |ui| self.console(ui, most));
            egui::CentralPanel::default().frame(egui::Frame::new().fill(theme::canvas_bg())).show(ui, |ui| {
                self.preview.ui(ui, &self.link);
                if self.link.program_name.is_empty() {
                    let r = ui.max_rect();
                    ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, i18n::t("Open a G-code file, or send one from GCarve (File › Send to GCarve Control)"), egui::FontId::proportional(theme::FONT_SIZE), theme::text_dim());
                }
            });
        });
        self.settings_ui(&ctx);
        self.surfacing_ui(&ctx);
        self.start_ui(&ctx);
        let window = self.settings.is_some() || self.surfacing.is_some() || self.start.is_some();
        if self.link.stop_alert {
            (self.settings, self.surfacing, self.start) = (None, None, None); // nothing in front of the red bar
        } else if window && self.link.connected() && !self.link.idle() {
            egui::Area::new("stop-on-top".into()).order(egui::Order::Debug).fixed_pos(self.stop_rect.min).constrain(false).show(&ctx, |ui| {
                if filled(ui, true, "STOP", STOP_RED, 110.0).clicked() {
                    self.link.stop();
                }
            });
        }
        #[cfg(not(target_arch = "wasm32"))]
        super::keep_awake(self.link.streaming); // from this thread only: Windows keeps the request per thread
        crate::widgets::focus_ring(&ctx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// inbox #385: with no frames at all (window covered or minimized) the link still talks to the machine
    #[test]
    fn the_link_is_kept_running_between_frames() {
        let keeper = Keeper::new();
        let mut link = Link::default();
        link.connect_sim();
        assert!(!link.st.valid, "nothing was read yet");
        keeper.give(&mut link);
        assert!(!link.connected(), "the screen holds the stand-in between frames");
        std::thread::sleep(std::time::Duration::from_millis(600));
        keeper.take(&mut link);
        assert!(link.connected() && link.st.valid, "the keeper polled the controller while no frame ran: {:?}", link.log);
        // while a frame holds it, the thread leaves it alone, and a second take changes nothing
        keeper.take(&mut link);
        assert!(link.connected());
    }

    #[test]
    fn keys_jog_only_when_switched_on_and_never_from_the_console() {
        crate::ui_e2e::sandbox();
        let mut h = egui_kittest::Harness::builder().with_size(egui::vec2(1280.0, 820.0)).with_max_steps(400).build_eframe(|cc| ControlApp::new(cc, None));
        // the machine runs on the real clock: a frame, a pause, and so on until it has settled
        let settle = |h: &mut egui_kittest::Harness<'static, ControlApp>| {
            for _ in 0..12 {
                h.run_steps(1);
                std::thread::sleep(std::time::Duration::from_millis(40));
            }
        };
        // the link sits with the keeper between frames: ask for it as a frame does
        fn link<R>(h: &mut egui_kittest::Harness<'static, ControlApp>, f: impl FnOnce(&mut Link) -> R) -> R {
            let a = h.state_mut();
            a.keeper.take(&mut a.link);
            let r = f(&mut a.link);
            a.keeper.give(&mut a.link);
            r
        }
        link(&mut h, |l| l.connect_sim());
        settle(&mut h);
        link(&mut h, |l| l.unlock());
        settle(&mut h);
        let moved = |h: &mut egui_kittest::Harness<'static, ControlApp>, key| {
            let was = link(h, |l| l.st.mpos);
            h.key_press(key);
            settle(h);
            let now = link(h, |l| l.st.mpos);
            (now.x - was.x).abs() + (now.y - was.y).abs() + (now.z - was.z).abs() > 1e-3
        };
        let console = h.state().key_lists[0].center();
        let away = egui::pos2(640.0, 300.0);
        h.event(egui::Event::PointerMoved(away));
        assert!(!moved(&mut h, egui::Key::ArrowRight), "off until switched on");
        h.state_mut().cfg.key_jog = true;
        assert!(moved(&mut h, egui::Key::ArrowRight), "on: the arrow jogs: {:?}", link(&mut h, |l| (l.state().to_string(), l.st.mpos, l.log.clone())));
        h.event(egui::Event::PointerMoved(console));
        for k in [egui::Key::ArrowRight, egui::Key::ArrowDown, egui::Key::PageDown] {
            assert!(!moved(&mut h, k), "pointer over the console: {k:?}");
        }
        for pressed in [true, false] {
            h.event(egui::Event::PointerButton { pos: console, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE });
            h.run_steps(1);
        }
        h.event(egui::Event::PointerMoved(away));
        assert!(!moved(&mut h, egui::Key::ArrowRight), "the console was clicked: it keeps the keys");
        for pressed in [true, false] {
            h.event(egui::Event::PointerButton { pos: away, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE });
            h.run_steps(1);
        }
        h.state_mut().surfacing = Some(surfacing_defaults(false));
        assert!(!moved(&mut h, egui::Key::ArrowRight), "a dialog is open");
        h.state_mut().surfacing = None;
        assert!(moved(&mut h, egui::Key::ArrowRight), "a click elsewhere gives the keys back");
    }

    /// Every button that moves the machine or runs a job, pressed with the mouse against the simulated controller. GBurn's
    /// Start closed its card and started nothing for two weeks (Dec 2026): its tests started jobs by command.
    #[test]
    fn every_button_that_moves_the_machine_works_with_the_mouse() {
        type H = egui_kittest::Harness<'static, ControlApp>;
        crate::ui_e2e::sandbox();
        // tall enough that nothing has to be scrolled into view
        let mut h: H = egui_kittest::Harness::builder().with_size(egui::vec2(1280.0, 1500.0)).with_max_steps(400).build_eframe(|cc| ControlApp::new(cc, None));
        h.run_steps(3);
        fn link<R>(h: &mut H, f: impl FnOnce(&mut Link) -> R) -> R {
            let a = h.state_mut();
            a.keeper.take(&mut a.link);
            let r = f(&mut a.link);
            a.keeper.give(&mut a.link);
            r
        }
        // the machine runs on the real clock
        fn wait(h: &mut H, what: &str, f: impl Fn(&Link) -> bool) {
            let t0 = std::time::Instant::now();
            while t0.elapsed().as_secs() < 20 {
                h.run_steps(1);
                if link(h, |l| f(l)) {
                    return;
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            panic!("{what}: {:?}", link(h, |l| (l.state().to_string(), l.st.mpos, l.last_error.clone(), l.log.clone())));
        }
        // the label's button (`dialog` = the one in the open dialog, not the panel's), pressed and let go with the pointer
        fn press(h: &mut H, label: &str, dialog: bool) {
            use egui_kittest::kittest::{By, NodeT, Queryable};
            h.run_steps(3);
            let at: Vec<egui::Rect> = h.root().query_all(By::new())
                .filter(|n| {
                    let a = n.accesskit_node();
                    a.label().as_deref() == Some(label) && !a.is_disabled() && matches!(a.role(), egui::accesskit::Role::Button | egui::accesskit::Role::CheckBox)
                })
                .map(|n| n.rect())
                .filter(|r| !dialog || (380.0..900.0).contains(&r.center().x))
                .collect();
            assert_eq!(at.len(), 1, "one enabled button {label:?}: {at:?}");
            let pos = at[0].center();
            h.event(egui::Event::PointerMoved(pos));
            h.run_steps(1);
            for pressed in [true, false] {
                h.event(egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE });
                h.run_steps(1);
            }
        }
        // a stop ends with the controller's reset, a moment after it stands still: a person is never that quick
        fn stopped(h: &mut H, what: &str) {
            wait(h, what, |l| !l.streaming && l.st.rpm == 0.0 && l.idle());
            for _ in 0..10 {
                h.run_steps(1);
                std::thread::sleep(std::time::Duration::from_millis(30));
            }
            let was = link(h, |l| (l.st.mpos.x, l.st.mpos.y, l.st.mpos.z));
            std::thread::sleep(std::time::Duration::from_millis(150));
            h.run_steps(1);
            assert_eq!(link(h, |l| (l.st.mpos.x, l.st.mpos.y, l.st.mpos.z)), was, "{what}: nothing moves any more");
        }
        let idle = |l: &Link| l.idle();
        let pos = |h: &mut H| link(h, |l| l.st.mpos);
        // Start, tick the box, Start in the card: the job must run and the card must be gone
        fn start(h: &mut H, button: &str) {
            press(h, button, false);
            assert!(h.state().start.as_ref().is_some_and(|d| d.errors.is_empty()), "{button} opens the check without errors");
            press(h, "I checked all of this", true);
            press(h, "Start", true);
            assert!(h.state().start.is_none() && link(h, |l| l.streaming), "{button}: the job runs");
        }

        press(&mut h, "Connect", false);
        wait(&mut h, "Connect", |l| l.connected() && l.alarm());
        press(&mut h, "Unlock", false);
        wait(&mut h, "Unlock", idle);
        press(&mut h, "4", false);
        for (b, k) in [("X+", 0), ("Y+", 1), ("Z\u{2212}", 2), ("X\u{2212}", 0), ("X+", 0)] {
            let was = pos(&mut h);
            press(&mut h, b, false);
            wait(&mut h, b, |l| {
                let d = [l.st.mpos.x - was.x, l.st.mpos.y - was.y, l.st.mpos.z - was.z][k];
                idle(l) && (d.abs() - 4.0).abs() < 0.01 && (d > 0.0) == b.ends_with('+')
            });
            if b.starts_with('Z') {
                press(&mut h, "1", false); // up an inch, clear of the simulator's plate at -4
                press(&mut h, "Z+", false);
                wait(&mut h, "Z+", |l| idle(l) && (l.st.mpos.z + 3.0).abs() < 0.01);
                press(&mut h, "4", false);
            }
        }
        press(&mut h, "Zero XYZ", false);
        wait(&mut h, "Zero XYZ", |l| idle(l) && l.work_zero_set() && l.st.wpos().x.abs() + l.st.wpos().y.abs() + l.st.wpos().z.abs() < 0.001);

        // a job with a tool change: Start, Hold, Resume, the new bit, Stop, Resume from line, STOP
        let mut g = String::from("G20 G90\nT1 M6\nM3 S10000\nG0 X0 Y0 Z0.2\nG1 Z-0.1 F60\nG1 X2 F60\nG0 Z0.5\nM5\nT2 M6\nM3 S10000\nG0 X0 Y0\nG1 Z-0.1 F60\n");
        (1..=200).for_each(|i| g += &format!("G1 X{:.2} F60\n", i as f64 * 0.1));
        g += "G0 Z0.5\nM5\nM30\n";
        link(&mut h, |l| l.load_program("job.nc", &g));
        start(&mut h, "Start");
        wait(&mut h, "the first bit", |l| l.tool_wait().is_some_and(|t| t.contains("T1")) && l.idle());
        press(&mut h, "Continue", false);
        wait(&mut h, "cutting", |l| l.state() == "Run" && l.st.wpos().z < 0.0 && l.st.wpos().x > 0.2);
        press(&mut h, "Hold", false);
        wait(&mut h, "Hold", |l| l.hold());
        let held = pos(&mut h);
        std::thread::sleep(std::time::Duration::from_millis(200));
        h.run_steps(2);
        assert_eq!(pos(&mut h).x, held.x, "standing still on Hold");
        press(&mut h, "Resume", false);
        wait(&mut h, "Resume", |l| l.streaming && !l.hold() && l.st.mpos.x > held.x + 0.1);
        wait(&mut h, "the second bit", |l| l.tool_wait().is_some_and(|t| t.contains("T2")) && l.idle());
        press(&mut h, "Continue", false);
        wait(&mut h, "Continue", |l| l.tool_wait().is_none() && l.st.wpos().z < 0.0 && l.st.wpos().x > 2.2);
        press(&mut h, "Stop", false);
        stopped(&mut h, "Stop");
        let again = format!("Resume from line {}", link(&mut h, |l| l.stopped_line.unwrap()));
        let from = pos(&mut h);
        start(&mut h, &again);
        wait(&mut h, "it lifts first", |l| l.st.mpos.z > from.z + 0.2);
        wait(&mut h, &again, |l| l.st.wpos().z < 0.0 && l.st.rpm > 0.0 && l.st.mpos.x > from.x);
        press(&mut h, "STOP", false);
        stopped(&mut h, "STOP");
        // Stop the job while it waits for a bit
        start(&mut h, "Start");
        wait(&mut h, "the first bit", |l| l.tool_wait().is_some() && l.idle());
        press(&mut h, "Stop the job", false);
        stopped(&mut h, "Stop the job");

        // the moves that are no program
        let was = pos(&mut h);
        assert!(was.x > 4.2, "away from the zero");
        press(&mut h, "Go to X0 Y0", false);
        wait(&mut h, "Go to X0 Y0", |l| idle(l) && l.st.wpos().x.abs() < 0.001 && l.st.wpos().y.abs() < 0.001 && l.st.mpos.z >= was.z);
        link(&mut h, |l| l.load_program("small.nc", "G20 G90\nM3 S10000\nG0 X0 Y0 Z0.2\nG1 Z-0.1 F100\nG1 X10 F100\nG1 Y10\nG0 Z0.5\nM5\nM30\n"));
        press(&mut h, "Outline the job", false);
        wait(&mut h, "Outline the job", |l| l.st.wpos().x > 5.0 && l.st.wpos().z > 0.0);
        wait(&mut h, "the outline's end", idle);
        press(&mut h, "Spindle on", false);
        wait(&mut h, "Spindle on", |l| l.st.rpm > 0.0 && l.idle());
        press(&mut h, "Spindle off", false);
        wait(&mut h, "Spindle off", |l| l.st.rpm == 0.0 && l.idle());
        press(&mut h, "Warm up", false);
        // the simulator doesn't hold M5 back until the G4 is over as grbl does: only that it was sent
        wait(&mut h, "Warm up", |l| l.log.iter().any(|t| t.starts_with("Spindle warm-up")));
        press(&mut h, "STOP", false);
        stopped(&mut h, "STOP while warming up");
        {
            let c = &mut h.state_mut().cfg; // the simulator's surface is the plate itself; a quick probe
            (c.plate, c.probe_max, c.probe_feed) = (0.0, 1.8, 100.0);
        }
        press(&mut h, "Probe Z", false);
        wait(&mut h, "Probe Z", |l| l.probing);
        wait(&mut h, "the plate", |l| !l.probing && idle(l) && l.log.iter().any(|t| t.contains("PRB")));
        press(&mut h, "Probe the surface", false);
        wait(&mut h, "Probe the surface", |l| l.leveling().is_some() && !idle(l));
        press(&mut h, "Cancel probing", false);
        wait(&mut h, "Cancel probing", |l| l.leveling().is_none() && idle(l));
        // Park needs a homed machine
        press(&mut h, "Home", false);
        wait(&mut h, "Home", |l| idle(l) && l.st.mpos.x.abs() + l.st.mpos.y.abs() + l.st.mpos.z.abs() < 0.3);
        // which way Y counts is known once it has moved after homing
        link(&mut h, |l| l.jog(0.0, 1.0, 0.0, 500.0));
        wait(&mut h, "a jog", |l| idle(l) && l.st.mpos.y > 0.9);
        press(&mut h, "Park", false);
        wait(&mut h, "Park", |l| idle(l) && l.st.mpos.y > 90.0);
    }

    /// inbox #439: the console's top edge drags, and the height stays put afterwards
    #[test]
    fn the_console_is_dragged_taller() {
        crate::ui_e2e::sandbox();
        let mut h = egui_kittest::Harness::builder().with_size(egui::vec2(1280.0, 820.0)).with_max_steps(400).build_eframe(|cc| ControlApp::new(cc, None));
        h.run_steps(3);
        let r = h.state().key_lists[0];
        let (from, to) = (egui::pos2(r.center().x, r.top() + 3.0), egui::pos2(r.center().x, r.top() + 3.0 - 120.0));
        let press = |h: &mut egui_kittest::Harness<'static, ControlApp>, pos, pressed| h.event(egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE });
        h.event(egui::Event::PointerMoved(from));
        h.run_steps(2);
        press(&mut h, from, true);
        h.run_steps(1);
        for i in 1..=6 {
            h.event(egui::Event::PointerMoved(from.lerp(to, i as f32 / 6.0)));
            h.run_steps(1);
        }
        press(&mut h, to, false);
        h.run_steps(10);
        let now = h.state().key_lists[0].height();
        assert!((now - r.height() - 120.0).abs() < 3.0, "{} -> {now}", r.height());
        assert!((h.state().cfg.console_h - now).abs() < 1.5);
    }

    #[test]
    fn positions_read_in_the_screens_unit() {
        assert_eq!(fmt(1.0, false), " 1.0000");
        assert_eq!(fmt(1.0, true), " 25.400");
        assert_eq!(fmt(-0.5, true), "-12.700");
    }

    /// Machine settings open during a job: the window lies over the header, and STOP still works with the mouse
    #[test]
    fn stop_works_with_a_window_open() {
        crate::ui_e2e::sandbox();
        let mut h = egui_kittest::Harness::builder().with_size(egui::vec2(1280.0, 820.0)).with_max_steps(400).build_eframe(|cc| ControlApp::new(cc, None));
        let link = |h: &mut egui_kittest::Harness<'static, ControlApp>, f: &mut dyn FnMut(&mut Link)| {
            let a = h.state_mut();
            a.keeper.take(&mut a.link);
            f(&mut a.link);
            a.keeper.give(&mut a.link);
        };
        link(&mut h, &mut |l| l.connect_sim());
        for _ in 0..12 {
            h.run_steps(1);
            std::thread::sleep(std::time::Duration::from_millis(30));
        }
        link(&mut h, &mut |l| l.unlock());
        for _ in 0..12 {
            h.run_steps(1);
            std::thread::sleep(std::time::Duration::from_millis(30));
        }
        link(&mut h, &mut |l| l.jog(40.0, 0.0, 0.0, 20.0));
        h.state_mut().settings = Some(std::array::from_fn(|_| "1".into()));
        for _ in 0..12 {
            h.run_steps(1);
            std::thread::sleep(std::time::Duration::from_millis(30));
        }
        let mut st = String::new();
        link(&mut h, &mut |l| st = l.state().into());
        assert!(st == "Jog" || st == "Run", "{st}");
        let pos = h.state().stop_rect.center();
        h.event(egui::Event::PointerMoved(pos));
        h.run_steps(1);
        for pressed in [true, false] {
            h.event(egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE });
            h.run_steps(1);
        }
        let mut stopping = false;
        link(&mut h, &mut |l| stopping = l.stopping() || l.hold());
        assert!(stopping && h.state().settings.is_some());
    }

    /// Review of 2026-12-30: the job sent a second time stayed the first one, under the same name.
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn a_job_sent_again_replaces_the_loaded_one() {
        let f = std::env::temp_dir().join(format!("gcarve-again-{}.nc", std::process::id()));
        std::fs::write(&f, "G20 G90\nM3 S9000\nG1 X1 F20\nM5\n").unwrap();
        let key = f.to_string_lossy().into_owned();
        crate::ui_e2e::sandbox();
        let mut h: egui_kittest::Harness<'static, ControlApp> = egui_kittest::Harness::builder().with_max_steps(400).build_eframe(|cc| ControlApp::new(cc, None));
        let a = h.state_mut();
        a.keeper.take(&mut a.link); // (held by the screen for the whole test)
        h.state_mut().load_queued(&key);
        assert_eq!(h.state().link.program.lines.len(), 4);
        std::fs::write(&f, "G20 G90\nM3 S9000\nG1 X1 F20\nG1 X2\nM5\n").unwrap();
        std::fs::File::options().write(true).open(&f).unwrap().set_modified(std::time::SystemTime::now() + std::time::Duration::from_secs(5)).unwrap();
        h.state_mut().link.streaming = true;
        h.state_mut().sent_again();
        assert_eq!(h.state().link.program.lines.len(), 4, "never under a running job");
        h.state_mut().link.streaming = false;
        h.state_mut().sent_again();
        assert_eq!(h.state().link.program.lines.len(), 5);
        let _ = std::fs::remove_file(&f);
    }
}
