//! The embedded machine + bit databases and their two pickers (Board dialog: machine; Tool Library: bits).

#[allow(unused_imports)] // a file may only use it under one cfg
use gcarve_ui::i18n;
use eframe::egui;
use gcarve_core::catalog::Catalog;
use gcarve_core::document::MachineLimits;
use std::sync::OnceLock;

mod files {
    include!(concat!(env!("OUT_DIR"), "/catalog_files.rs"));
}

static LOADED: OnceLock<Catalog> = OnceLock::new();

/// Desktop: the embedded files, parsed on first use (~0.1 s). Web: the copy fetched by `prefetch` (empty until it
/// arrives; the pickers say so).
pub fn get() -> &'static Catalog {
    #[cfg(not(target_arch = "wasm32"))]
    return LOADED.get_or_init(|| Catalog::load(files::MACHINES, files::BITS, files::CHIPLOAD).0);
    #[cfg(target_arch = "wasm32")]
    {
        static EMPTY: OnceLock<Catalog> = OnceLock::new();
        let _ = files::MACHINES;
        LOADED.get().unwrap_or_else(|| EMPTY.get_or_init(Catalog::default))
    }
}

/// Bits taken from the catalog before 0.1.96 don't know the most their maker allows: looked up here, or a spindle that can't
/// go slowly enough pushed them past it without a word. (Web: once the catalog has arrived.) True = something was filled in.
pub fn fill_limits(tools: &mut [gcarve_core::document::Tool]) -> bool {
    let mut found = false;
    static LIMITS: OnceLock<std::collections::HashMap<&'static str, i32>> = OnceLock::new();
    for t in tools.iter_mut().filter(|t| t.max_rpm == 0 && !t.catalog.is_empty()) {
        if get().bits.is_empty() {
            return false;
        }
        let limits = LIMITS.get_or_init(|| get().bits.iter().filter_map(|b| Some((b.id.as_str(), b.max_rpm.filter(|m| *m > 0.0)? as i32))).collect());
        t.max_rpm = limits.get(t.catalog.as_str()).copied().unwrap_or(0);
        found |= t.max_rpm > 0;
    }
    found
}

/// Web: "loading" / an error while the database isn't here yet; None = ready (always on the desktop).
pub fn status() -> Option<String> {
    if LOADED.get().is_some() {
        return None;
    }
    #[cfg(target_arch = "wasm32")]
    return Some(FETCH_ERR.get().cloned().unwrap_or_else(|| i18n::t("Loading the bit & machine database…").into()));
    #[cfg(not(target_arch = "wasm32"))]
    None
}

#[cfg(target_arch = "wasm32")]
static FETCH_ERR: OnceLock<String> = OnceLock::new();

/// Web: start downloading /data/catalog.json (same origin as the app) once; repaint when it lands. The URL carries
/// the version from /data/catalog.ver, so browsers and Cloudflare keep the big file until the data changes.
pub fn prefetch(ctx: &egui::Context) {
    #[cfg(target_arch = "wasm32")]
    {
        static STARTED: OnceLock<()> = OnceLock::new();
        if STARTED.set(()).is_err() {
            return;
        }
        let origin = web_sys::window().and_then(|w| w.location().origin().ok()).unwrap_or_default();
        let ctx = ctx.clone();
        let base = format!("{origin}/data/");
        ehttp::fetch(ehttp::Request::get(format!("{base}catalog.ver")), move |v| {
            let ver = v.ok().filter(|v| v.ok).and_then(|v| v.text().map(|t| t.trim().to_string())).filter(|t| t.len() <= 40 && t.chars().all(|c| c.is_ascii_alphanumeric())).unwrap_or_default();
            fetch_catalog(format!("{base}catalog.json?v={ver}"), ctx);
        });
    }
    #[cfg(not(target_arch = "wasm32"))]
    let _ = ctx;
}

#[cfg(target_arch = "wasm32")]
fn fetch_catalog(url: String, ctx: egui::Context) {
    {
        ehttp::fetch(ehttp::Request::get(url), move |r| {
            let parsed = r.map_err(|e| e.to_string()).and_then(|r| if r.ok { Catalog::from_published(r.text().unwrap_or_default()) } else { Err(format!("HTTP {}", r.status)) });
            match parsed {
                Ok(c) => {
                    let _ = LOADED.set(c);
                }
                Err(e) => {
                    let _ = FETCH_ERR.set(i18n::tf("Bit & machine database not available ({e}): reload to try again", &[("e", &e)]));
                }
            }
            ctx.request_repaint();
        });
    }
}


/// One line describing the limits in force.
pub fn limits_line(m: &MachineLimits) -> String {
    let mut parts = Vec::new();
    if m.rpm_max > 0.0 {
        parts.push(if m.rpm_min > 0.0 { format!("{:.0}–{:.0} RPM", m.rpm_min, m.rpm_max) } else { format!("≤ {:.0} RPM", m.rpm_max) });
    }
    if m.feed_xy > 0.0 {
        parts.push(format!("≤ {:.0} in/min", m.feed_xy));
    }
    if m.travel_x > 0.0 {
        parts.push(format!("travel {:.0} × {:.0} × {:.0} in", m.travel_x, m.travel_y, m.travel_z));
    }
    if m.tool_slots > 0 {
        parts.push(i18n::tf("ATC {tool_slots} slots", &[("tool_slots", &m.tool_slots)]));
    }
    let (kc, _) = gcarve_core::pipeline::class_factor(&m.class);
    if kc < 1.0 {
        parts.push(format!("{} machine: suggested feeds in wood at {:.0}% of the industrial chip load", m.class, kc * 100.0));
    }
    parts.join(" · ")
}

#[cfg(test)]
mod limit_tests {
    #[test]
    fn a_bit_kept_from_an_older_version_learns_its_makers_limit() {
        let b = super::get().bits.iter().find(|b| b.max_rpm.is_some_and(|m| m < 16000.0)).unwrap();
        let t = |id: &str, max| gcarve_core::document::Tool { catalog: id.into(), max_rpm: max, ..Default::default() };
        let mut l = [t(&b.id, 0), t("", 0), t("no-such-bit", 0), t(&b.id, 5)];
        super::fill_limits(&mut l);
        assert_eq!(l.map(|t| t.max_rpm), [b.max_rpm.unwrap() as i32, 0, 0, 5]);
    }
}
