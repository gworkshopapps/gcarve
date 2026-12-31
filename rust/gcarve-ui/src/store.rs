// "But Mary kept all these things, and pondered them in her heart." Luke 2:19 (KJV)
//! Small persisted key -> text store for the bit library, user posts and preferences: a file per key in the GCarve
//! config folder on the desktop (same folder as the account token in cloud.rs), browser localStorage on the web.
//! The folder / key prefix is the app's name (`set_app`, default "GCarve").

static APP: std::sync::OnceLock<&'static str> = std::sync::OnceLock::new();

/// Call once at start, before any load/save ("GSketch" → ~/Library/Application Support/GSketch, `gsketch.<key>`).
pub fn set_app(name: &'static str) {
    let _ = APP.set(name);
}
/// The app's name given to `set_app`
pub fn app() -> &'static str {
    APP.get().copied().unwrap_or("GCarve") // never translated: it names the settings folder / storage keys
}

/// %APPDATA%\<App>, ~/Library/Application Support/<App>, or ~/.config/<app>
#[cfg(not(target_arch = "wasm32"))]
pub fn config_dir() -> Option<std::path::PathBuf> {
    if cfg!(target_os = "windows") {
        std::env::var("APPDATA").ok().map(|a| std::path::PathBuf::from(a).join(app()))
    } else if cfg!(target_os = "macos") {
        std::env::var("HOME").ok().map(|h| std::path::PathBuf::from(h).join("Library/Application Support").join(app()))
    } else {
        std::env::var("XDG_CONFIG_HOME").ok().map(std::path::PathBuf::from).or_else(|| std::env::var("HOME").ok().map(|h| std::path::PathBuf::from(h).join(".config"))).map(|c| c.join(app().to_lowercase()))
    }
}

/// `key` is a file name like "tools.json"; env `<APP>_<KEY>_FILE` (desktop) overrides the path, as the Qt app does for tools.
pub fn load(key: &str) -> Option<String> {
    try_load(key).ok().flatten()
}

/// It is there, but could not be opened (another program holds it, no permission): nobody knows what is in it, so nothing
/// may be written over it.
#[derive(Debug, PartialEq)]
pub struct Held;

/// None = not there, or no text at all (`keep_unreadable` puts such a file aside before it is written anew)
pub fn try_load(key: &str) -> Result<Option<String>, Held> {
    if HELD.with_borrow_mut(|h| h.iter_mut().find(|h| h.0 == key && h.1 > 0).map(|h| h.1 -= 1).is_some()) {
        return Err(Held);
    }
    if let Some(kept) = MEMORY.with_borrow(|m| m.as_ref().map(|m| m.get(key).cloned())) {
        return Ok(kept);
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let Some(p) = path_for(key) else { return Ok(None) };
        // (Notepad saves a byte-order mark in front: with it the file read as no JSON at all)
        let mut text = std::fs::read_to_string(&p);
        for _ in 0..4 {
            // Windows: a virus scanner or a backup holds the file for a moment (writing waits for them, too)
            if !cfg!(windows) || text.as_ref().map_or_else(|e| matches!(e.kind(), std::io::ErrorKind::NotFound | std::io::ErrorKind::InvalidData), |_| true) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(40));
            text = std::fs::read_to_string(&p);
        }
        match text {
            Ok(s) => Ok(Some(s.strip_prefix('\u{feff}').map(str::to_string).unwrap_or(s))),
            Err(e) if matches!(e.kind(), std::io::ErrorKind::NotFound | std::io::ErrorKind::InvalidData) => Ok(None),
            Err(_) => Err(Held),
        }
    }
    #[cfg(target_arch = "wasm32")]
    {
        let store = web_sys::window().and_then(|w| w.local_storage().ok().flatten()).ok_or(Held)?;
        store.get_item(&format!("{}.{key}", app().to_lowercase())).map_err(|_| Held)
    }
}

static FROZEN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Stop writing preferences (tests and smoke runs that press every button must not change this computer's settings).
pub fn freeze() {
    FROZEN.store(true, std::sync::atomic::Ordering::Relaxed);
}

thread_local! {
    static HELD: std::cell::RefCell<Vec<(String, u32)>> = const { std::cell::RefCell::new(Vec::new()) };
    static REFUSED: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
    static MEMORY: std::cell::RefCell<Option<std::collections::HashMap<String, String>>> = const { std::cell::RefCell::new(None) };
}
/// Tests of what is kept between starts: from here on this thread's settings live in memory, empty to begin with.
pub fn in_memory() {
    MEMORY.set(Some(Default::default()));
}

/// Tests: another program holds this setting for the next `times` reads.
pub fn hold_in_memory(key: &str, times: u32) {
    HELD.set(vec![(key.into(), times)]);
}

/// Tests: these settings can't be written (a full disk, a read-only file).
pub fn refuse_in_memory(keys: &[&str]) {
    REFUSED.set(keys.iter().map(|k| k.to_string()).collect());
}
/// Tests with several computers in one program: this thread's settings changed for another computer's.
pub fn swap_memory(with: std::collections::HashMap<String, String>) -> std::collections::HashMap<String, String> {
    MEMORY.replace(Some(with)).unwrap_or_default()
}

/// true after `freeze`: also no pickers, downloads, browsers or other programs (UI tests press every button)
pub fn frozen() -> bool {
    FROZEN.load(std::sync::atomic::Ordering::Relaxed)
}

pub fn save(key: &str, text: &str) {
    try_save(key, text);
}

/// Before a JSON file of the user's own things (bits, machines) is written again: one that is there but does not
/// read (edited by hand with a slip, cut short) loads as "nothing", and the next save put the stock list over it.
/// It is kept beside it as `<name>.bad` first.
pub fn keep_unreadable(key: &str) {
    #[cfg(not(target_arch = "wasm32"))]
    if let Some(p) = path_for(key).filter(|_| !frozen()) {
        keep_unreadable_at(&p);
    }
    #[cfg(target_arch = "wasm32")]
    let _ = key;
}

#[cfg(not(target_arch = "wasm32"))]
fn keep_unreadable_at(p: &std::path::Path) -> bool {
    let Ok(bytes) = std::fs::read(p) else { return false };
    // (saved in another encoding, "Ø6" in ANSI: `load` reads nothing of it, so it has to count as unreadable here too)
    let text = std::str::from_utf8(&bytes).unwrap_or_default();
    if serde_json::from_str::<serde_json::Value>(text.trim_start_matches('\u{feff}')).is_ok() {
        return false;
    }
    let mut bad = p.as_os_str().to_os_string();
    bad.push(".bad");
    std::fs::copy(p, bad).is_ok()
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod unreadable_tests {
    #[test]
    fn a_settings_file_that_does_not_read_is_kept_before_it_is_written_over() {
        let dir = std::env::temp_dir().join(format!("gcarve-store-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("tools.json");
        std::fs::write(&p, "{\"tools\": [{\"name\": \"My 1/4 in\",]}").unwrap(); // a slip of the hand
        assert!(super::keep_unreadable_at(&p));
        assert!(std::fs::read_to_string(dir.join("tools.json.bad")).unwrap().contains("My 1/4 in"));
        std::fs::write(&p, b"{\"tools\":[{\"name\":\"\xd86 mm\"}]}").unwrap(); // good, but in ANSI
        std::fs::remove_file(dir.join("tools.json.bad")).unwrap();
        assert!(super::keep_unreadable_at(&p) && dir.join("tools.json.bad").exists());
        std::fs::write(&p, "\u{feff}{\"tools\": []}").unwrap(); // good, with Notepad's mark in front
        std::fs::remove_file(dir.join("tools.json.bad")).unwrap();
        assert!(!super::keep_unreadable_at(&p) && !dir.join("tools.json.bad").exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

/// `save`, and whether it was written (the browser's storage and a disk can be full)
pub fn try_save(key: &str, text: &str) -> bool {
    if REFUSED.with_borrow(|r| r.iter().any(|k| k == key)) {
        return false;
    }
    if MEMORY.with_borrow_mut(|m| m.as_mut().map(|m| m.insert(key.into(), text.into())).is_some()) {
        return true;
    }
    if FROZEN.load(std::sync::atomic::Ordering::Relaxed) {
        return true;
    }
    #[cfg(not(target_arch = "wasm32"))]
    if let Some(p) = path_for(key) {
        if let Some(dir) = p.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        return write_file(&p, text.as_bytes()).is_ok();
    }
    #[cfg(target_arch = "wasm32")]
    if let Some(s) = web_sys::window().and_then(|w| w.local_storage().ok().flatten()) {
        return s.set_item(&format!("{}.{key}", app().to_lowercase()), text).is_ok();
    }
    false
}

/// Writes a file whole or not at all: beside it first, then swapped in. Writing over it cuts the old file to nothing
/// first, so a full disk, a lost network drive or a crash half way left neither the old drawing nor the new one.
#[cfg(not(target_arch = "wasm32"))]
pub fn write_file(path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let path = &std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf()); // a link stays a link
    // a file its owner marked read-only stays: the swap below only needs rights on the folder, and replaced it
    if std::fs::metadata(path).is_ok_and(|m| m.permissions().readonly()) {
        return Err(std::io::Error::new(std::io::ErrorKind::PermissionDenied, "the file is read-only"));
    }
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(format!(".{}.tmp-write", std::process::id()));
    let tmp = path.with_file_name(name);
    let mut f = match std::fs::File::create(&tmp) {
        Ok(f) => f,
        // a folder that takes no new files, only changes to this one: the old way. Never for another reason: on a full
        // disk this fails too, and writing over the file then leaves it empty
        Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => return std::fs::write(path, bytes),
        Err(e) => return Err(e),
    };
    // (some network drives answer a full sync with "not supported": the write itself went through)
    let done = f.write_all(bytes).and_then(|()| f.sync_all().or_else(|e| if e.kind() == std::io::ErrorKind::Unsupported { Ok(()) } else { Err(e) }));
    drop(f);
    let done = done.and_then(|()| {
        if let Ok(m) = std::fs::metadata(path) {
            let _ = std::fs::set_permissions(&tmp, m.permissions());
        }
        // Windows: a virus scanner or indexer may hold the file for a moment
        let mut r = std::fs::rename(&tmp, path);
        for _ in 0..5 {
            if r.is_ok() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(40));
            r = std::fs::rename(&tmp, path);
        }
        r
    });
    if done.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    done
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    #[test]
    fn a_read_only_file_is_not_replaced() {
        let dir = std::env::temp_dir().join(format!("gcarve-ro-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("keep.tlp");
        std::fs::write(&p, "mine").unwrap();
        let mut perm = std::fs::metadata(&p).unwrap().permissions();
        perm.set_readonly(true);
        std::fs::set_permissions(&p, perm.clone()).unwrap();
        assert!(super::write_file(&p, b"new").is_err());
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "mine");
        #[allow(clippy::permissions_set_readonly_false)]
        perm.set_readonly(false);
        std::fs::set_permissions(&p, perm).unwrap();
        super::write_file(&p, b"new").unwrap();
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "new");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// GCARVE_FULL_DISK=<a small mounted disk image>: filled to the last byte, a save fails and the old file stays
    #[test]
    #[ignore]
    fn a_full_disk_keeps_the_old_file() {
        let dir = std::path::PathBuf::from(std::env::var("GCARVE_FULL_DISK").unwrap());
        let (p, old) = (dir.join("Door.tlp"), vec![7u8; 400_000]);
        super::write_file(&p, &old).unwrap();
        for (n, size) in [100_000usize, 4096, 512, 1].into_iter().enumerate() {
            for i in 0.. {
                if std::fs::write(dir.join(format!("fill-{n}-{i}")), vec![1u8; size]).is_err() {
                    break;
                }
            }
            assert!(super::write_file(&p, &vec![8u8; 500_000]).is_err());
            assert_eq!(std::fs::read(&p).unwrap(), old, "filled in pieces of {size}");
        }
    }

    #[test]
    fn a_file_is_replaced_whole_and_nothing_is_left_beside_it() {
        let dir = std::env::temp_dir().join(format!("gcarve-write-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("Door sign.tlp");
        super::write_file(&p, b"one").unwrap();
        super::write_file(&p, b"two").unwrap();
        assert_eq!(std::fs::read(&p).unwrap(), b"two");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        assert!(super::write_file(&dir.join("missing/x.tlp"), b"x").is_err());
        #[cfg(unix)]
        {
            let link = dir.join("link.tlp");
            std::os::unix::fs::symlink(&p, &link).unwrap();
            super::write_file(&link, b"three").unwrap();
            assert!(link.is_symlink() && std::fs::read(&p).unwrap() == b"three");
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn path_for(key: &str) -> Option<std::path::PathBuf> {
    let var = format!("{}_{}_FILE", app().to_uppercase(), key.split('.').next().unwrap_or(key).to_ascii_uppercase());
    if let Ok(p) = std::env::var(var) {
        return Some(p.into());
    }
    config_dir().map(|d| d.join(key))
}

pub fn remove(key: &str) {
    if MEMORY.with_borrow_mut(|m| m.as_mut().map(|m| m.remove(key)).is_some()) {
        return;
    }
    if FROZEN.load(std::sync::atomic::Ordering::Relaxed) {
        return;
    }
    #[cfg(not(target_arch = "wasm32"))]
    if let Some(p) = path_for(key) {
        let _ = std::fs::remove_file(p);
    }
    #[cfg(target_arch = "wasm32")]
    if let Some(s) = web_sys::window().and_then(|w| w.local_storage().ok().flatten()) {
        let _ = s.remove_item(&format!("{}.{key}", app().to_lowercase()));
    }
}
