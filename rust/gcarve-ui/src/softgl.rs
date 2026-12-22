// "For thou wilt light my candle: the LORD my God will enlighten my darkness." Psalms 18:28 (KJV)
//! Windows: no usable OpenGL 2 (a PC or VM without a graphics driver, Remote Desktop, an old driver): start again on
//! the Mesa software renderer shipped in the package's `software\` folder. glutin links wgl* to opengl32.dll at load,
//! so Mesa's must sit beside the exe; beside the installed exe it would replace a GPU's own OpenGL, so the exe and
//! `software\*.dll` are copied to %LOCALAPPDATA%\<App>\software-gl and that copy runs (llvmpipe, then softpipe when
//! llvmpipe dies at once, e.g. x64 emulation on Arm). The starter waits, windowless. The copy is told where the real
//! program lives (`installed`), so Install update replaces that one and the next start copies the new program over.
//! Same scheme as GSketch's / GBurn's main.rs (inbox #302).

/// set in the copy's environment
fn once_var() -> String {
    format!("{}_SOFTWARE_GL", crate::store::app().to_uppercase())
}
fn installed_var() -> String {
    format!("{}_INSTALLED", crate::store::app().to_uppercase())
}

/// The copy's exit code for "no window on this renderer either" (it shows no message of its own).
pub const NO_WINDOW: i32 = 86;

/// true in the copy running on the software renderer
pub fn is_copy() -> bool {
    std::env::var_os(once_var()).is_some()
}

/// The installed program: this one, or the one that started this software-rendering copy.
pub fn installed() -> Option<std::path::PathBuf> {
    std::env::var_os(installed_var()).map(Into::into).or_else(|| std::env::current_exe().ok())
}

/// Environment a program started from here must not inherit (an updated program starts on the real driver first).
pub fn clean(cmd: &mut std::process::Command) -> &mut std::process::Command {
    cmd.env_remove(once_var()).env_remove(installed_var()).env_remove("GALLIUM_DRIVER")
}

/// The window could not be opened: run the software-rendering copy and wait for it. true = it ran (the caller exits
/// quietly); false = no software renderer here, or it failed too (the caller says so). In the copy itself this exits
/// with `NO_WINDOW` for its starter.
/// ponytail: a crash of another kind in the copy's first 10 s also starts it again on softpipe.
#[cfg(windows)]
pub fn relaunch() -> bool {
    if is_copy() {
        std::process::exit(NO_WINDOW);
    }
    let run = || -> Option<()> {
        let exe = std::env::current_exe().ok()?;
        let name = exe.file_name()?.to_os_string();
        let soft = exe.parent()?.join("software");
        let dir = std::path::PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join(crate::store::app()).join("software-gl");
        std::fs::create_dir_all(&dir).ok()?;
        for (src, to) in [(exe.clone(), dir.join(&name)), (soft.join("opengl32.dll"), dir.join("opengl32.dll")), (soft.join("libgallium_wgl.dll"), dir.join("libgallium_wgl.dll"))] {
            let a = std::fs::metadata(&src).ok()?;
            if !std::fs::metadata(&to).is_ok_and(|b| b.len() == a.len() && b.modified().ok() >= a.modified().ok()) {
                // (a copy just closed by Install update › Restart may still be going away: a few tries)
                (0..15).find(|&k| {
                    if k > 0 {
                        std::thread::sleep(std::time::Duration::from_millis(200));
                    }
                    std::fs::copy(&src, &to).is_ok()
                })?;
            }
        }
        // true = it ran; false = no window on that renderer, or it died at once
        let go = |driver: &str| {
            let t = std::time::Instant::now();
            let st = std::process::Command::new(dir.join(&name)).args(std::env::args_os().skip(1)).env(once_var(), "1").env(installed_var(), &exe).env("GALLIUM_DRIVER", driver).status().ok()?;
            Some(st.code() != Some(NO_WINDOW) && (st.success() || t.elapsed().as_secs() > 10))
        };
        if go("llvmpipe")? {
            return Some(());
        }
        go("softpipe").filter(|ok| *ok).map(|_| ())
    };
    run().is_some()
}

#[cfg(not(windows))]
pub fn relaunch() -> bool {
    false
}

/// Windows: a start that never drew its first frame (the graphics driver crashed or hung inside OpenGL, so nothing
/// was shown, not even a message: inbox #302, AMD E1 APU) leaves the `starting` mark; the start after it, and every
/// start from then on (`software-gl`), goes straight to the software renderer. true = start the software copy now.
pub fn hung_before() -> bool {
    if !cfg!(windows) || is_copy() {
        return false;
    }
    // a mark this young is another copy still starting (two files opened together, a second double-click), no hung
    // driver: that switched the computer to the slow renderer for good
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let mark = crate::store::load("starting");
    let young = mark.as_deref().is_some_and(|m| starting_now(m, now));
    let st = crate::store::load("software-gl").is_some() || (mark.is_some() && !young);
    if st {
        crate::store::save("software-gl", "the graphics driver never drew a frame");
    }
    if !young {
        crate::store::save("starting", &now.to_string());
    }
    st
}

fn starting_now(mark: &str, now: u64) -> bool {
    mark.trim().parse::<u64>().is_ok_and(|t| t <= now && now - t < 15)
}

#[test]
fn a_second_start_right_after_the_first_is_no_hung_driver() {
    assert!(starting_now("1000", 1003) && !starting_now("1000", 1020) && !starting_now("1", 1_800_000_000) && !starting_now("x", 5));
}

/// The first frame was drawn: this driver works (see `hung_before`).
pub fn drew() {
    if cfg!(windows) {
        crate::store::remove("starting");
    }
}
