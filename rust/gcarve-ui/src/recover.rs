// "And I will restore to you the years that the locust hath eaten" Joel 2:25 (KJV)
//! Never lose work to a refresh or a crash. Web: `set_dirty` sets window.<app>Dirty (gcarveDirty, gsketchDirty) (index.html's beforeunload
//! prompt reads it). Both: a recovery copy of the project goes to browser storage / the config folder 3 s after the
//! last change, offered back at the next start; a normal quit (`App::on_exit`) or a save removes it.

use crate::store;

pub struct Recovery {
    pub name: String,
    pub time_ms: f64,
    pub json: String,
}

const KEY: &str = "recover";

/// The browser's copies live in IndexedDB (from GSketch 0.1.45): written to the disk before it says so. localStorage was up
/// to a minute late (gone when the browser was killed) and holds 5 MB. It is read as before, and used while the database is
/// away (iPhones close it behind a page's back): a copy in there is always the newer one.
#[cfg(target_arch = "wasm32")]
mod page {
    use wasm_bindgen::prelude::*;
    #[wasm_bindgen(inline_js = r#"
// on: only an app that waited for gc_copies_open reads them back at its next start; any other keeps to localStorage
let db = null, full = false, app = "", on = false;
// two tabs at once: each keeps its own copy (the second one's Discard, or its own work, took the first one's away)
let slot = "";
const had = {}, at = k => app + "." + k;
const free = i => new Promise(r => { try { navigator.locks.request(app + ".copy" + i, { ifAvailable: true }, l => { r(!!l); return l ? new Promise(() => {}) : undefined; }).catch(() => r(false)); } catch (_) { r(true); } });
const kept = i => { const k = "recover" + (i || ""); try { return had[k] !== undefined || localStorage.getItem(at(k)) !== null; } catch (_) { return had[k] !== undefined; } };
const claim = async () => {
  if (typeof navigator === "undefined" || !navigator.locks) return;
  // a copy nobody is working on first, else the first free place
  for (const want of [true, false]) for (let i = 0; i < 9; i++) if ((!want || kept(i)) && await free(i)) { slot = i ? String(i) : ""; return; }
};
const beside = (k, v) => { try { v === null ? localStorage.removeItem(at(k)) : localStorage.setItem(at(k), v); return true; } catch (_) { return false; } };
const open = then => {
  try {
    const o = indexedDB.open(app + "-recovery", 1);
    o.onupgradeneeded = () => o.result.createObjectStore("copies");
    o.onsuccess = () => { db = o.result; db.onclose = () => { db = null; }; db.onversionchange = () => { db.close(); db = null; }; then(); };
    o.onerror = o.onblocked = () => then();
  } catch (_) { then(); }
};
// what is kept is read once, before the app starts and asks for it; a database that never answers doesn't hold it up
export function gc_copies_open(name) {
  on = true; app = name;
  return new Promise(done => {
    // once: a second claim (the 3 s timer, on every normal start) moved this tab off the copy it had offered
    let asked = false;
    const ready = () => { if (!asked) { asked = true; claim().then(done, done); } };
    if (typeof indexedDB === "undefined") return ready();
    setTimeout(ready, 3000);
    open(() => {
      if (!db) return ready();
      try {
        const c = db.transaction("copies").objectStore("copies").openCursor();
        c.onerror = () => ready();
        c.onsuccess = () => {
          if (!c.result) return ready();
          had[c.result.key] = c.result.value;
          c.result.continue();
        };
      } catch (_) { ready(); }
    });
  });
}
export function gc_copies_get(name, k) {
  app = name; k += slot;
  let v = null;
  try { v = localStorage.getItem(at(k)); } catch (_) {}
  return v ?? had[k] ?? undefined;
}
// undefined takes it away; false = the last one could not be kept
export function gc_copies_put(name, k, v) {
  app = name; v = v ?? null; k += slot;
  delete had[k];
  if (!on) return beside(k, v);
  if (!db) { open(() => {}); return beside(k, v); }
  try {
    const t = db.transaction("copies", "readwrite", { durability: "strict" }), s = t.objectStore("copies");
    v === null ? s.delete(k) : s.put(v, k);
    t.oncomplete = () => { full = false; beside(k, null); };
    t.onabort = () => { full = v !== null && !beside(k, v); };
    return !full;
  } catch (_) {
    db = null;
    open(() => {});
    return beside(k, v);
  }
}
"#)]
    extern "C" {
        pub fn gc_copies_open(app: &str) -> js_sys::Promise;
        pub fn gc_copies_get(app: &str, key: &str) -> Option<String>;
        pub fn gc_copies_put(app: &str, key: &str, text: Option<&str>) -> bool;
    }
}

/// Web: await this before the app starts (`load` asks at once); desktop: nothing to wait for.
pub async fn ready() {
    #[cfg(target_arch = "wasm32")]
    let _ = wasm_bindgen_futures::JsFuture::from(page::gc_copies_open(&store::app().to_lowercase())).await;
}

/// Desktop: this running copy of the app keeps its own safety copy (before `load`). Two at once shared one: the second
/// offered the first one's live work as lost, and its Discard or its own work took it away. A copy nobody is working on is
/// taken first, so it is offered. The lock goes with the process, also after a crash.
#[cfg(not(target_arch = "wasm32"))]
pub fn claim() {
    let Some(dir) = store::config_dir().filter(|_| !store::frozen()) else { return };
    let _ = std::fs::create_dir_all(&dir);
    for want in [true, false] {
        for n in 0..9 {
            if want && store::load(&slot_key(n)).is_none() {
                continue;
            }
            let Ok(f) = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(dir.join(format!("{KEY}{n}.lock"))) else { continue };
            if f.try_lock().is_ok() {
                SLOT.store(n, std::sync::atomic::Ordering::Relaxed);
                std::mem::forget(f); // held until the process ends
                return;
            }
        }
    }
}
#[cfg(not(target_arch = "wasm32"))]
static SLOT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
#[cfg(not(target_arch = "wasm32"))]
fn slot_key(n: u32) -> String {
    if n == 0 { KEY.into() } else { format!("{KEY}{n}") }
}
#[cfg(not(target_arch = "wasm32"))]
fn key() -> String {
    slot_key(SLOT.load(std::sync::atomic::Ordering::Relaxed))
}

fn put(text: Option<&str>) -> bool {
    #[cfg(target_arch = "wasm32")]
    return store::frozen() || page::gc_copies_put(&store::app().to_lowercase(), KEY, text);
    #[cfg(not(target_arch = "wasm32"))]
    match text {
        Some(t) => store::try_save(&key(), t),
        None => {
            store::remove(&key());
            true
        }
    }
}

fn get() -> Option<String> {
    #[cfg(target_arch = "wasm32")]
    return page::gc_copies_get(&store::app().to_lowercase(), KEY);
    #[cfg(not(target_arch = "wasm32"))]
    store::load(&key())
}

pub fn set_dirty(dirty: bool) {
    page_flag("Dirty", dirty) // the page reads this very name: never translated (it was, and no language but English got the warning);
}

/// Web: window.<app>Open while a drawing is on screen, saved or not: the page then asks before a reload or leaving
/// too (a reload would start the app over).
pub fn set_open(open: bool) {
    page_flag("Open", open);
}

fn page_flag(name: &str, on: bool) {
    #[cfg(target_arch = "wasm32")]
    if let Some(w) = web_sys::window() {
        let _ = js_sys::Reflect::set(&w, &format!("{}{name}", store::app().to_lowercase()).into(), &on.into());
    }
    #[cfg(not(target_arch = "wasm32"))]
    let _ = (name, on);
}

pub fn save(name: &str, json: &str) {
    if cfg!(test) && std::env::var_os(format!("{}_RECOVER_FILE", store::app().to_uppercase())).is_none() {
        return; // tests never write into the real config folder
    }
    let time_ms = js_now();
    // written by hand: json!() would copy the project text first (a big drawing's copy went over the web app's memory)
    let q = |t: &str| serde_json::to_string(t).unwrap_or_default();
    let kept = put(Some(&format!("{{\"json\":{},\"name\":{},\"time\":{}}}", q(json), q(name), serde_json::Number::from_f64(time_ms).map_or("0".into(), |n| n.to_string()))));
    KEPT.store(kept, std::sync::atomic::Ordering::Relaxed);
}

static KEPT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

/// false = the last recovery copy could not be written (a drawing too big for the browser's storage, a full disk)
pub fn kept() -> bool {
    KEPT.load(std::sync::atomic::Ordering::Relaxed)
}

pub fn load() -> Option<Recovery> {
    let v: serde_json::Value = serde_json::from_str(&get()?).ok()?;
    let json = v.get("json")?.as_str()?.to_string();
    if json.is_empty() {
        return None;
    }
    Some(Recovery { name: v.get("name").and_then(|n| n.as_str()).unwrap_or(crate::i18n::t("Untitled")).to_string(), time_ms: v.get("time").and_then(|t| t.as_f64()).unwrap_or(0.0), json })
}

pub fn clear() {
    put(None);
}

fn js_now() -> f64 {
    #[cfg(target_arch = "wasm32")]
    {
        js_sys::Date::now()
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0.0, |d| d.as_millis() as f64)
    }
}

/// the time a recovery copy was written, in the local time zone
pub fn when(time_ms: f64) -> String {
    #[cfg(target_arch = "wasm32")]
    {
        if time_ms > 0.0 {
            return js_sys::Date::new(&time_ms.into()).to_locale_string("default", &eframe::wasm_bindgen::JsValue::UNDEFINED).into();
        }
    }
    #[cfg(not(target_arch = "wasm32"))]
    if let Some(t) = chrono::DateTime::from_timestamp_millis(time_ms as i64) {
        return t.with_timezone(&chrono::Local).format("%b %-d, %-I:%M %p").to_string();
    }
    String::new()
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    /// Names other code looks up (the page's flags, a folder, a browser feature) are never translated: in every
    /// language but English the page never saw the unsaved-work flag (code review 2026-12-21).
    #[test]
    fn names_for_other_code_are_not_translated() {
        for (file, src) in [("recover.rs", include_str!("recover.rs")), ("color.rs", include_str!("color.rs")), ("help.rs", include_str!("help.rs"))] {
            for name in ["Dirty", "Open", "Downloads", "EyeDropper"] {
                assert!(!src.contains(&format!("t({name:?})")), "{file}: {name} goes through the translation");
            }
        }
    }

    /// The page's side in node (when it is there): an app that doesn't wait for the database keeps to localStorage, under
    /// its own name, where it finds the copy again; one whose database is away does too.
    #[test]
    fn without_the_database_copies_go_where_they_are_read() {
        let js = include_str!("recover.rs").split("inline_js = r#\"").nth(1).unwrap().split("\"#)]").next().unwrap();
        let test = r#"
const m = {}; globalThis.localStorage = { getItem: k => m[k] ?? null, setItem: (k, v) => { m[k] = v; }, removeItem: k => { delete m[k]; } };
let opened = 0; globalThis.indexedDB = { open() { opened++; const o = {}; queueMicrotask(() => o.onerror()); return o; } };
const is = (a, b) => { if (JSON.stringify(a) !== JSON.stringify(b)) throw new Error(JSON.stringify([a, b])); };
is([gc_copies_put("gburn", "recover", "one"), m, opened], [true, { "gburn.recover": "one" }, 0]);
is(gc_copies_get("gburn", "recover"), "one");
gc_copies_put("gburn", "recover", undefined); is(m, {});
await gc_copies_open("gcarve"); is([gc_copies_put("gcarve", "recover", "two"), m], [true, { "gcarve.recover": "two" }]);
is(gc_copies_get("gcarve", "recover"), "two");
"#;
        let f = std::env::temp_dir().join(format!("gcarve-recover-{}.mjs", std::process::id()));
        std::fs::write(&f, format!("{js}{test}process.exit(0);")).unwrap();
        let o = std::process::Command::new("node").arg(&f).output();
        let _ = std::fs::remove_file(&f);
        if let Ok(o) = o {
            assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        }
    }

    #[test]
    fn a_recovery_copy_comes_back_until_it_is_cleared() {
        let f = std::env::temp_dir().join(format!("gcarve-recover-{}.json", std::process::id()));
        std::env::set_var("GCARVE_RECOVER_FILE", &f);
        super::save("Door sign", "{\"x\":1}");
        let r = super::load().expect("copy");
        assert_eq!((r.name.as_str(), r.json.as_str()), ("Door sign", "{\"x\":1}"));
        assert!(!super::when(r.time_ms).is_empty());
        super::clear();
        assert!(super::load().is_none());
    }
}
