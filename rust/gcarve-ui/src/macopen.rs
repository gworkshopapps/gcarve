//! Files opened from Finder on macOS (a double-click on a project, a drop on the Dock icon, "Open With").
//! macOS hands those to the app's delegate, not to the command line, and winit's delegate has no method for it:
//! AppKit then says "GCarve cannot open files in the GCarve Project format" (owner 2026-12-15, a .tlp
//! double-clicked on the desktop). `install()` (before the event loop runs) waits for the app to start launching,
//! then gives winit's delegate class an `application:openURLs:` that queues the paths; the app drains `take()`
//! each frame and opens them like files named on the command line. Shared with GSketch and GBurn.
//!
//! The same delegate also has no `applicationShouldTerminate:`: Quit from the Dock, logging out and restarting ended the
//! app without a word about unsaved work (review 2026-12-30; the guard is GSketch's, from its macmenu.rs). The app says
//! each frame with `hold_quit` whether something would be lost; then such a quit is refused, the app comes to the front
//! and `quit_asked` tells it to go through its own quit, which asks. A log out is cancelled by it, as macOS shows.
use objc2::runtime::{AnyClass, AnyObject, ClassBuilder, Imp, Sel};
use objc2::{class, msg_send, sel};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

static QUEUE: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());
static HOLD: AtomicBool = AtomicBool::new(false);
static ASKED: AtomicBool = AtomicBool::new(false);
static WAKE: Mutex<Option<eframe::egui::Context>> = Mutex::new(None);

/// the files asked for since the last call
pub fn take() -> Vec<PathBuf> {
    std::mem::take(&mut *QUEUE.lock().unwrap())
}

/// the window to wake when a file arrives while the app sits idle
pub fn set_waker(ctx: &eframe::egui::Context) {
    *WAKE.lock().unwrap() = Some(ctx.clone());
}

/// Unsaved work, an upload on its way, a machine running: don't end without asking.
pub fn hold_quit(hold: bool) {
    HOLD.store(hold, Ordering::Relaxed);
}

/// The system asked the app to quit and was refused: once, then the app's own quit takes over.
pub fn quit_asked() -> bool {
    ASKED.swap(false, Ordering::Relaxed)
}

/// `applicationShouldTerminate:` of the delegate: 1 = NSTerminateNow, 0 = NSTerminateCancel
extern "C-unwind" fn should_terminate(_this: &AnyObject, _cmd: Sel, app: *mut AnyObject) -> usize {
    if !HOLD.load(Ordering::Relaxed) {
        return 1;
    }
    ASKED.store(true, Ordering::Relaxed);
    // SAFETY: main thread; the application is the sender (or null: a message to nil does nothing). Hidden windows draw
    // no frames, and the question has to be seen.
    unsafe {
        let _: () = msg_send![app, unhide: std::ptr::null_mut::<AnyObject>()];
        let _: () = msg_send![app, activateIgnoringOtherApps: true];
    }
    if let Some(ctx) = &*WAKE.lock().unwrap() {
        ctx.request_repaint();
    }
    0
}

/// `application:openURLs:` of the delegate: NSArray<NSURL *> → paths
extern "C-unwind" fn open_urls(_this: &AnyObject, _cmd: Sel, _app: *mut AnyObject, urls: *mut AnyObject) {
    if urls.is_null() {
        return;
    }
    // SAFETY: AppKit passes an NSArray of NSURL on the main thread; count / objectAtIndex: / path / UTF8String
    // are plain getters, and the C string is copied before the pool can drop it
    unsafe {
        let n: usize = msg_send![urls, count];
        for i in 0..n {
            let url: *mut AnyObject = msg_send![urls, objectAtIndex: i];
            let path: *mut AnyObject = msg_send![url, path];
            if path.is_null() {
                continue;
            }
            let c: *const std::ffi::c_char = msg_send![path, UTF8String];
            if !c.is_null() {
                QUEUE.lock().unwrap().push(PathBuf::from(std::ffi::CStr::from_ptr(c).to_string_lossy().into_owned()));
            }
        }
    }
    if let Some(ctx) = &*WAKE.lock().unwrap() {
        ctx.request_repaint();
    }
}

/// NSApplicationWillFinishLaunchingNotification: the delegate exists now, and the open request has not come yet
extern "C-unwind" fn launching(_this: &AnyObject, _cmd: Sel, _note: *mut AnyObject) {
    // SAFETY: main thread; the delegate is winit's object, its class gets one more method ("v@:@@" = void,
    // self, _cmd, two objects), which is what `open_urls` is
    unsafe {
        let app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
        let delegate: *mut AnyObject = msg_send![app, delegate];
        if delegate.is_null() {
            return;
        }
        let cls = objc2::ffi::object_getClass(delegate.cast()) as *mut AnyClass;
        let imp: Imp = std::mem::transmute(open_urls as extern "C-unwind" fn(&AnyObject, Sel, *mut AnyObject, *mut AnyObject));
        let files = objc2::ffi::class_addMethod(cls, sel!(application:openURLs:), imp, c"v@:@@".as_ptr());
        // "Q@:@" = NSUInteger, self, _cmd, one object
        let imp: Imp = std::mem::transmute(should_terminate as extern "C-unwind" fn(&AnyObject, Sel, *mut AnyObject) -> usize);
        let quit = objc2::ffi::class_addMethod(cls, sel!(applicationShouldTerminate:), imp, c"Q@:@".as_ptr());
        // false = the class has such a method already (winit's own some day, or the app's): then ours is never asked
        if !(files.as_bool() && quit.as_bool()) {
            eprintln!("macopen: the app delegate has its own openURLs / shouldTerminate ({} / {})", files.as_bool(), quit.as_bool());
        }
    }
}

/// Call once, before the event loop starts.
pub fn install() {
    let Some(mut b) = ClassBuilder::new(c"GWorkshopOpenWatcher", class!(NSObject)) else { return };
    // SAFETY: `launching` has the signature of a notification method (one object argument, no result); the
    // watcher object lives for the life of the program (the centre does not keep it alive)
    unsafe {
        b.add_method(sel!(launching:), launching as extern "C-unwind" fn(_, _, _));
        let cls = b.register();
        let watcher: *mut AnyObject = msg_send![cls, new];
        let centre: *mut AnyObject = msg_send![class!(NSNotificationCenter), defaultCenter];
        let name: *mut AnyObject = msg_send![class!(NSString), stringWithUTF8String: c"NSApplicationWillFinishLaunchingNotification".as_ptr()];
        let _: () = msg_send![centre, addObserver: watcher, selector: sel!(launching:), name: name, object: std::ptr::null_mut::<AnyObject>()];
    }
}
