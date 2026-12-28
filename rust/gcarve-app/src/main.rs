// "And whatsoever ye do, do it heartily, as to the Lord, and not unto men." Colossians 3:23 (KJV)
//! GCarve app entry: native window (Windows, macOS, Linux) or the browser canvas (wasm32). Same App either way.

#[allow(unused_imports)] // a file may only use it under one cfg
use gcarve_ui::i18n;
mod app;
mod app_icons;
mod allsheets;
mod enginetext;
// shared with GSketch (../gcarve-ui): `crate::theme` etc. keep working
use gcarve_ui::{cloud, fonts, icons, recover, spacemouse, store, theme, widgets};
#[cfg(all(feature = "screenshot", not(target_arch = "wasm32")))]
use gcarve_ui::shot;
mod bands;
#[cfg(all(target_os = "macos", not(test)))]
mod macmenu;
mod bitbrowser;
mod boxview;
mod canvas;
#[cfg(not(target_arch = "wasm32"))]
mod cli;
mod catalog;
mod control;
mod cutlist; // GCarve Control (machine screen): `gcarve --control [file]`, `?control` on the web
mod edit_ops;
mod files;
mod stepfile;
mod turnview;
mod guides;
mod palette;
mod params;
mod popups;
mod reliefs;
mod setupsheet;
mod inspector;
mod layers;
mod machinebrowser;
mod mcp;
mod mouse;
mod onboarding;
mod library;
mod shell;
mod tabs;
mod templates;
mod simview;
// ---- CAM dialogs / simulation ----
mod dialogs;
#[cfg(not(target_arch = "wasm32"))]
mod jobs;
mod playback;
mod posts;
mod toollib;
mod vtdb;
mod view3d;
mod text;
mod tools;
mod transform;
mod units;
#[cfg(test)]
mod ui_e2e;

#[cfg(not(target_arch = "wasm32"))]
fn main() -> eframe::Result {
    // `gcarve check | export | convert | info | posts | mcp …`: the command line, no window (cli.rs)
    if let Some(code) = cli::run(std::env::args().skip(1)) {
        std::process::exit(code);
    }
    if std::env::args().nth(1).as_deref() == Some("--mcp") {
        mcp::stdio_bridge();
        return Ok(());
    }
    if std::env::args().nth(1).as_deref() == Some("--dwg-to-dxf") {
        // helper for files::dwg_to_dxf: success = DXF text on stdout, failure = exit 1 with the message on stdout
        use std::io::{Read, Write};
        let mut bytes = Vec::new();
        let _ = std::io::stdin().read_to_end(&mut bytes);
        let (text, code) = match files::dwg_to_dxf_inproc(&bytes) {
            Ok(t) => (t, 0),
            Err(e) => (e, 1),
        };
        let _ = std::io::stdout().write_all(text.as_bytes());
        std::process::exit(code);
    }
    if std::env::args().nth(1).as_deref() == Some("--step-to-stl") {
        // helper for stepfile::load: success = a binary STL on stdout, failure = exit 1 with the message on stdout
        use std::io::{Read, Write};
        let mut bytes = Vec::new();
        let _ = std::io::stdin().read_to_end(&mut bytes);
        let (out, code) = match stepfile::load_inproc(&bytes) {
            Ok(t) => (stepfile::to_stl(&t), 0),
            Err(e) => (e.into_bytes(), 1),
        };
        let _ = std::io::stdout().write_all(&out);
        std::process::exit(code);
    }
    if std::env::args().any(|a| a == "--control") {
        return control::run_native();
    }
    // a crash can't reach the network from a dying thread: it is written to the config folder and sent at the next
    // start (signed in only, see app.rs `report_last_crash`)
    std::panic::set_hook(Box::new(|info| {
        eprintln!("{info}");
        store::save("crash.txt", &format!("v{} {}: {info} {}", env!("CARGO_PKG_VERSION"), std::env::consts::OS, app::command_trail()));
        gcarve_ui::help::stopped();
    }));
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default().with_title(i18n::t("GCarve")).with_inner_size(dev_size().unwrap_or([1500.0, 900.0])).with_min_inner_size(if dev_size().is_some() { [320.0, 400.0] } else { [900.0, 500.0] }).with_icon(window_icon()),
        // macOS 26: tearing the window down and carrying on (eframe's run_and_return) trips AppKit's Touch Bar
        // bookkeeping ("Cannot remove an observer … nextResponder": GCarve quit unexpectedly on the close button,
        // egui#2768); ending the process with the window avoids it
        run_and_return: !cfg!(target_os = "macos"),
        ..Default::default()
    };
    // dev: GCARVE_START_FAIL=<text> behaves as if the window could not be opened (Windows with software\: the
    // software-rendering copy starts, where the switch is ignored; else the message)
    if let Some(e) = std::env::var("GCARVE_START_FAIL").ok().filter(|_| !gcarve_ui::softgl::is_copy()) {
        if gcarve_ui::softgl::relaunch() {
            return Ok(());
        }
        gcarve_ui::help::start_failed(&e);
        std::process::exit(1);
    }
    // the graphics driver crashed or hung silently last time (#302): straight to the software renderer
    if gcarve_ui::softgl::hung_before() && gcarve_ui::softgl::relaunch() {
        return Ok(());
    }
    #[cfg(target_os = "macos")]
    gcarve_ui::macopen::install(); // files opened from Finder reach the app (the delegate has no method for them)
    let r = eframe::run_native(i18n::t("GCarve"), options, Box::new(|cc| Ok(Box::new(app::App::new(cc)))));
    // inbox #252: a PC whose graphics driver can't give a window made the program do nothing at all
    if let Err(e) = &r {
        // no OpenGL 2 here: start again on the Mesa software renderer the Windows package carries (#302)
        if gcarve_ui::softgl::relaunch() {
            return Ok(());
        }
        gcarve_ui::help::start_failed(&e.to_string());
    }
    r
}

/// The browser build's allocator: the system one, except that running out of memory panics with the size, so the
/// panic hook shows the "stopped, Reload" banner and the error log says what ran out (2026-11-21: a bare
/// "RuntimeError: unreachable" with nothing on screen). wasm32 panics abort, so this never unwinds through an allocator.
#[cfg(target_arch = "wasm32")]
struct ReportOom;

#[cfg(target_arch = "wasm32")]
#[global_allocator]
static ALLOC: ReportOom = ReportOom;

/// Memory set aside at start and given back when memory runs out, so the panic message, the banner and the error
/// report can still be made (2026-11-30: the report itself ran out and only "unreachable" reached the log).
#[cfg(target_arch = "wasm32")]
static RESERVE: std::sync::atomic::AtomicPtr<u8> = std::sync::atomic::AtomicPtr::new(std::ptr::null_mut());
#[cfg(target_arch = "wasm32")]
const RESERVE_LAYOUT: std::alloc::Layout = match std::alloc::Layout::from_size_align(4 << 20, 16) { Ok(l) => l, Err(_) => panic!() };

#[cfg(target_arch = "wasm32")]
fn out_of_memory(bytes: usize) -> ! {
    static ONCE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if ONCE.swap(true, std::sync::atomic::Ordering::Relaxed) {
        std::process::abort(); // the report itself could not get memory
    }
    let r = RESERVE.swap(std::ptr::null_mut(), std::sync::atomic::Ordering::Relaxed);
    if !r.is_null() {
        unsafe { std::alloc::GlobalAlloc::dealloc(&std::alloc::System, r, RESERVE_LAYOUT) }
    }
    let in_use = core::arch::wasm32::memory_size(0) * 65536 >> 20;
    panic!("out of memory: {} MB more needed, {in_use} MB in use", (bytes >> 20).max(1));
}

#[cfg(target_arch = "wasm32")]
unsafe impl std::alloc::GlobalAlloc for ReportOom {
    unsafe fn alloc(&self, l: std::alloc::Layout) -> *mut u8 {
        let p = unsafe { std::alloc::System.alloc(l) };
        if p.is_null() { out_of_memory(l.size()) }
        p
    }
    unsafe fn alloc_zeroed(&self, l: std::alloc::Layout) -> *mut u8 {
        let p = unsafe { std::alloc::System.alloc_zeroed(l) };
        if p.is_null() { out_of_memory(l.size()) }
        p
    }
    unsafe fn dealloc(&self, p: *mut u8, l: std::alloc::Layout) {
        unsafe { std::alloc::System.dealloc(p, l) }
    }
    unsafe fn realloc(&self, p: *mut u8, l: std::alloc::Layout, new: usize) -> *mut u8 {
        let q = unsafe { std::alloc::System.realloc(p, l, new) };
        if q.is_null() { out_of_memory(new) }
        q
    }
}

#[cfg(target_arch = "wasm32")]
fn main() {
    use eframe::wasm_bindgen::JsCast;
    RESERVE.store(unsafe { std::alloc::GlobalAlloc::alloc(&std::alloc::System, RESERVE_LAYOUT) }, std::sync::atomic::Ordering::Relaxed);
    // a crash is reported to the site's error log (admin overview) as well as the browser console
    std::panic::set_hook(Box::new(|info| {
        let trail = app::command_trail();
        let msg = if trail.is_empty() { info.to_string() } else { format!("{info} ({trail})") };
        web_sys::console::error_1(&msg.clone().into());
        store::save("crash.txt", &format!("v{} web: {msg}", env!("CARGO_PKG_VERSION"))); // offered as a report after Reload
        // the canvas stops answering after a panic: say so, and offer the reload (unsaved work is restored by recover.rs)
        if let Some(doc) = web_sys::window().and_then(|w| w.document()) {
            if doc.get_element_by_id("gcarve-crash").is_none() {
                if let Ok(el) = doc.create_element("div") {
                    el.set_id("gcarve-crash");
                    let _ = el.set_attribute("style", i18n::t("position:fixed;left:50%;top:16px;transform:translateX(-50%);z-index:9999;background:#3a1f1a;color:#fff;border:1px solid #e0603c;border-radius:8px;padding:12px 16px;font:14px system-ui,sans-serif;max-width:90vw"));
                    // error log #445: a browser tab has at most 4 GB; say so, or Reload and the same step runs out again
                    let oom = msg.contains("out of memory");
                    el.set_inner_html(&if oom {
                        format!("{} <a href=\"https://gcarve.app/download/\" style=\"color:#8ec5ff\">{}</a>", i18n::t("GCarve ran out of the memory a browser tab may use (4 GB): this drawing or toolpath is too big for the online app. Reload to get your drawing back, then try fewer shapes or a larger stepover, or use the free desktop app, which has no such limit:"), i18n::t("Download GCarve"))
                    } else {
                        i18n::t("GCarve hit a problem and stopped. It has been reported. <a href=\"\" style=\"color:#8ec5ff\">Reload</a> to continue: a copy of your drawing from a few seconds ago is offered back, and you can tell us what you were doing.").to_string()
                    });
                    if let Some(body) = doc.body() {
                        let _ = body.append_child(&el);
                    }
                }
            }
        }
        gcarve_ui::cloud::report_panic(&msg);
    }));
    wasm_bindgen_futures::spawn_local(async {
        let document = web_sys::window().unwrap().document().unwrap();
        let canvas = document.get_element_by_id("gcarve").unwrap().dyn_into::<web_sys::HtmlCanvasElement>().unwrap();
        gcarve_ui::recover::ready().await;
        let result = if control::requested() {
            eframe::WebRunner::new().start(canvas, eframe::WebOptions::default(), Box::new(|cc| Ok(Box::new(control::ControlApp::new(cc, None))))).await
        } else {
            eframe::WebRunner::new().start(canvas, eframe::WebOptions::default(), Box::new(|cc| Ok(Box::new(app::App::new(cc))))).await
        };
        if let Some(loading) = document.get_element_by_id("loading") {
            match result {
                Ok(_) => loading.remove(),
                Err(e) => loading.set_inner_html(&format!("GCarve couldn't start in this browser: {e:?}")),
            }
        }
    });
}

/// dev: `GCARVE_SIZE=1024x530` opens the window at that size (screenshots of small-screen layouts)
#[cfg(not(target_arch = "wasm32"))]
/// The window / taskbar icon. Without one eframe shows its own default icon (the owner saw a black hexagon,
/// 2026-10-17). On macOS an EMPTY one: the Dock keeps the bundle's appicon.icns, which is drawn smaller (app standard
/// section 7); a picture set here replaced it by the larger one for Windows and Linux.
fn window_icon() -> std::sync::Arc<eframe::egui::IconData> {
    if cfg!(target_os = "macos") {
        return Default::default();
    }
    let (width, height, rgba) = gcarve_ui::shot::png_rgba(include_bytes!("../../../app/branding/appicon-512.png")).unwrap_or((1, 1, vec![0; 4]));
    std::sync::Arc::new(eframe::egui::IconData { rgba, width, height })
}

fn dev_size() -> Option<[f32; 2]> {
    let v = std::env::var("GCARVE_SIZE").ok()?;
    let (w, h) = v.split_once('x')?;
    Some([w.parse().ok()?, h.parse().ok()?])
}
