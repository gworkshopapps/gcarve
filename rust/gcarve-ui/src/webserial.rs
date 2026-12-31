//! USB serial from the browser (Web Serial: Chrome, Edge, Opera on desktop), shared by GCarve and GBurn. The browser picks the device in its own
//! chooser (needs the click that pressed Connect, still within the page's user activation), then a JS read loop fills
//! an inbox the Link drains every frame. One port per page.

use wasm_bindgen::prelude::*;

#[wasm_bindgen(inline_js = r#"
let live = null, inbox = [], state = "", gen = 0, onHide = null, heldOnHide = false, napped = false, last = null, onGone = null;
// a hidden tab gets no frames, so nothing feeds the controller: send the app's "pause" bytes the moment the page hides
const holdNow = () => { if (live && onHide && onHide.length) { live({ bytes: onHide }); heldOnHide = true; } };
document.addEventListener("visibilitychange", () => { if (document.hidden) holdNow(); });
// "Leave this page?" stops the page for as long as somebody thinks about it, with the job running dry behind it; it is
// also the last moment with time enough for a byte to go out (GBurn's idea)
addEventListener("beforeunload", holdNow);
// the tab is closed, reloaded or left: nobody can stop the machine from here after this, so the app's "stop" goes out now.
// The browser may end the page before the port has taken it, and a killed browser sends nothing: best effort
addEventListener("pagehide", () => { if (live && onGone) live({ bytes: onGone }); });
// One open port. Runs in the page, or (open_paced) from its own source text in a worker, so it uses nothing outside itself.
// With `pace` it keeps GRBL's buffer full answer by answer, like GBurn's desktop thread (laser.rs `Paced`): a page only
// looks once a frame, and a picture's short lines run faster than that (GBurn ticket #469). Realtime bytes go out at
// once; ! holds the queue until ~, a reset drops it, a refused line, an alarm or a board that restarted by itself stops
// it until the app has seen it (drop / pace).
function engine(emit) {
  let port = null, writer = null, reader = null, closed = false;
  let q = [], fly = [], used = 0, cap = 0, pend = [], part = "", halt = false, held = false;
  // the computer slept: the machine ran dry mid-job, and must not go on by itself when it wakes, also when the board takes
  // no hold (it stands idle) or knows none (Marlin). Nothing more goes out until Resume (~, or `wake`) but what the page
  // says from its answer on (`first`: the pause bytes), which goes ahead of the job's lines (`pri`)
  let beat = Date.now(), slept = false, told = false, pri = [];
  const awake = () => { const gap = Date.now() - beat; beat += gap; if (gap > 5000 && cap && (q.length || fly.length)) { slept = true; told = false; emit({ slept: true }); } };
  const pulse = setInterval(awake, 1000);
  // bytes handed to the port that it hasn't taken yet, and what is written while `clear` throws those away
  let waiting = 0, hold = null, clearing = null;
  const put = b => {
    if (hold) { hold.push(b); return; }
    const w = writer;
    if (!w) return;
    waiting += b.length;
    w.write(Uint8Array.from(b)).then(() => { if (w === writer || closed) waiting -= b.length; }, e => { if (w === writer) emit({ lost: e.message }); });
  };
  // forget what isn't out yet, the port's own buffer included, so a Stop doesn't wait behind a job
  const clear = () => {
    if (hold) { hold = []; return; }
    const w = writer;
    if (!w) return;
    hold = []; waiting = 0; writer = null;
    clearing = (async () => {
      try { await w.abort(); } catch (_) {}
      try { w.releaseLock(); } catch (_) {}
      try { if (port && port.writable) writer = port.writable.getWriter(); } catch (e) { emit({ lost: e.message }); }
      const h = hold;
      hold = clearing = null;
      h.forEach(put);
    })();
  };
  const feed = () => {
    awake();
    let out = [], n = 0;
    while (pri.length && (!fly.length || used + pri[0].length <= cap)) { used += pri[0].length; fly.push(pri[0].length); out = out.concat(pri.shift()); }
    while (!held && !slept && n < q.length && (!fly.length || used + q[n].length <= cap)) {
      used += q[n].length; fly.push(q[n].length); out = out.concat(q[n++]);
    }
    q.splice(0, n);
    if (out.length) put(out);
  };
  const answers = bytes => {
    for (const c of bytes) {
      if (c !== 10) { if (c !== 13) part += String.fromCharCode(c); continue; }
      const l = part.trim(); part = "";
      if (l === "ok" || l.startsWith("error")) {
        used = Math.max(0, used - (fly.shift() || 0));
        if (l !== "ok") { halt = true; q = []; }
      } else if (l.startsWith("Grbl")) { used = 0; fly = []; q = []; halt = true; held = false; } // a restart answers nothing that waited, and the rest of a job must not follow
      else if (l.startsWith("ALARM")) { q = []; halt = true; }
    }
    feed();
  };
  async function open(p, baud, hardware) {
    await p.open({ baudRate: baud, bufferSize: 8192, flowControl: hardware ? "hardware" : "none" });
    if (closed) { try { await p.close(); } catch (_) {} return; }
    port = p;
    writer = port.writable.getWriter();
    const r = reader = port.readable.getReader();
    emit({ open: true });
    (async () => {
      let why = "the device closed";
      try {
        for (;;) {
          const { value, done } = await r.read();
          if (done) break;
          if (cap) answers(value);
          emit({ data: value });
        }
      } catch (e) { why = e.message; }
      finally { try { r.releaseLock(); } catch (_) {} }
      emit({ lost: why });
    })();
  }
  async function close() {
    closed = true; q = [];
    clearInterval(pulse);
    if (clearing) await clearing; // a stop written just before still goes out
    const p = port, r = reader, w = writer;
    port = reader = writer = null;
    try { if (r) await r.cancel(); } catch (_) {}
    // what was written just before (a reset, a stop) goes out first: until the port has taken it (at most half a second),
    // then a moment for the wire. Never w.close(): Chrome drains there and can't be stopped once it has begun, so a device
    // that takes nothing (no CTS under hardware flow control: a GRBL board opened as a Ruida) kept the port open for good
    if (w) {
      for (let k = 0; k < 25 && waiting > 0; k++) await new Promise(r => setTimeout(r, 20));
      await new Promise(r => setTimeout(r, 300));
      try { await w.abort(); } catch (_) {}
      try { w.releaseLock(); } catch (_) {}
    }
    try { if (p) await p.close(); } catch (_) {}
    emit({ closed: true });
  }
  return m => {
    if (m.open) return open(m.open, m.baud, m.hardware);
    if (m.close) return close();
    if (m.waiting) return waiting;
    if (m.clear) return clear();
    if (m.wake || m.drop !== undefined || m.pace !== undefined) { q = pri.concat(q); pri = []; slept = told = false; }
    if (m.wake) return feed();
    if (m.first) { told = slept; m = { bytes: m.first }; }
    if (m.pace !== undefined) {
      if (!m.pace) q.forEach(put);
      if (!m.pace) q = [];
      cap = m.pace; used = 0; fly = []; halt = false; part = "";
    } else if (m.drop !== undefined) {
      q = []; halt = false;
      if (m.drop) { used = 0; fly = []; }
    } else if (!cap) return put(m.bytes);
    else for (const c of m.bytes) {
      if (!pend.length && (c === 63 || c === 33 || c === 126 || c === 24 || c >= 128)) { // ? ! ~ reset, overrides
        if (c === 33) held = true;
        if (c === 126 || c === 24) held = slept = told = false;
        if (c === 24) {
          if (used) clear(); // a reset must not wait behind lines the port hasn't sent
          q = []; pri = []; fly = []; used = 0;
        }
        put([c]);
      } else {
        pend.push(c);
        if (c === 10) { if (!halt) (told ? pri : q).push(pend); pend = []; }
      }
    }
    feed();
  };
}
// ports close and open one after the other: a port still closing can't be opened again ("already open")
let tail = Promise.resolve();
const shut = send => { tail = Promise.allSettled([tail, send({ close: true })]); };
const same = (a, b) => a.usbVendorId === b.usbVendorId && a.usbProductId === b.usbProductId;
// the port opened inside a worker (the page's slow frames don't reach it); null when that can't be done: no Web Serial
// there, or two boards of the same kind, which a worker can't tell apart
async function inWorker(info, baud, hardware, emit) {
  if ((await navigator.serial.getPorts()).filter(p => same(p.getInfo(), info)).length !== 1) return null;
  const url = URL.createObjectURL(new Blob([`const e = (${engine})(m => { postMessage(m); if (m.closed) close(); }), same = ${same};
onmessage = async ({ data: m }) => {
  if (!m.open) return e(m);
  try { await e({ ...m, open: (await navigator.serial.getPorts()).find(p => same(p.getInfo(), m.open)) }); } catch (x) { postMessage({ failed: x.message }); }
};`], { type: "text/javascript" }));
  return new Promise(res => {
    let w, ended;
    const fail = () => { if (w) w.terminate(); URL.revokeObjectURL(url); res(null); };
    try { w = new Worker(url); } catch (_) { return fail(); }
    w.onerror = fail;
    w.onmessage = ({ data: m }) => {
      if (m.failed) return fail();
      if (m.open) { URL.revokeObjectURL(url); res(m => { w.postMessage(m); if (m.close) return new Promise(r => ended = r); }); }
      if (m.closed && ended) ended();
      emit(m);
    };
    w.postMessage({ open: { usbVendorId: info.usbVendorId, usbProductId: info.usbProductId }, baud, hardware });
  });
}
export function gc_serial_supported() { return !!(navigator.serial); }
export function gc_serial_state() { return state; }
export function gc_serial_open(baud, hardware, worker) {
  if (!navigator.serial) { state = "error: this browser has no Web Serial (use Chrome or Edge on a computer)"; return; }
  const my = ++gen; // a later open or close makes this one stale: its loop and its late port never touch the new state
  state = "opening"; inbox = [];
  if (live) { shut(live); live = null; }
  navigator.serial.requestPort({}).then(p => {
    if (my !== gen) return; // closed or reopened while the chooser was up: leave the device alone
    return attach(p, my, baud, hardware, worker);
  }).catch(e => { if (my === gen) state = e.name === "NotFoundError" ? "cancelled" : "error: " + e.message; });
}
function attach(p, my, baud, hardware, worker) {
  // ponytail: 5 s at most, so a browser that never finishes closing one port doesn't block every other one
  const mine = Promise.race([tail, new Promise(r => setTimeout(r, 5000))]).then(() => my === gen ? attachNow(p, my, baud, hardware, worker) : undefined);
  tail = mine.catch(() => {});
  return mine;
}
async function attachNow(p, my, baud, hardware, worker) {
  const info = p.getInfo();
  const emit = m => {
    if (my !== gen) return;
    if (m.data) {
      if (inbox.length > 1048576) inbox = [];
      for (const b of m.data) inbox.push(b);
      dispatchEvent(new Event("gc-link-data")); // for an app that answers between its frames (GBurn's Keeper)
    }
    else if (m.slept) {
      if (!live) return;
      if (onHide && onHide.length) { live({ first: Array.from(onHide) }); heldOnHide = napped = true; } else live({ wake: true });
    }
    else if (m.lost !== undefined && state.startsWith("open:")) state = "lost: " + m.lost;
  };
  let send = worker ? await inWorker(info, baud, hardware, emit) : null;
  if (!send && my === gen) {
    send = engine(emit);
    await send({ open: p, baud, hardware });
  }
  if (my !== gen) { if (send) await send({ close: true }); return; }
  live = send;
  last = { info, baud, hardware, worker };
  state = "open:" + (info.usbVendorId ? "USB " + info.usbVendorId.toString(16).padStart(4, "0") + ":" + info.usbProductId.toString(16).padStart(4, "0") : "serial port");
}
// the last port again without the chooser: a board that restarts when its port opens (native-USB ESP32 / STM32) comes
// back as a new device and the old one is "lost"; the page keeps its permission, so getPorts() lists it once it is back
export function gc_serial_reopen() {
  if (!navigator.serial || !last) return false;
  const my = ++gen, { info, baud, hardware, worker } = last;
  state = "opening"; inbox = [];
  const old = live;
  live = null;
  if (old) shut(old);
  (async () => {
    for (let k = 0; k < 24 && my === gen; k++) {
      await new Promise(r => setTimeout(r, 250));
      const p = (await navigator.serial.getPorts()).find(q => same(q.getInfo(), info));
      if (!p) continue;
      try { await attach(p, my, baud, hardware, worker); return; } catch (_) { try { await p.close(); } catch (_) {} } // not ready yet: try again
    }
    if (my === gen) state = "lost: the laser didn't come back after its board restarted";
  })();
  return true;
}
export function gc_serial_take() { const out = Uint8Array.from(inbox); inbox = []; return out; }
export function gc_serial_write(bytes) {
  if (!live) return false;
  live({ bytes: Uint8Array.from(bytes) });
  return true;
}
export function gc_serial_waiting() { return (live && live({ waiting: true })) | 0; }
export function gc_serial_clear() { if (live) live({ clear: true }); }
export function gc_serial_pace(cap) { if (live) live({ pace: cap }); }
export function gc_serial_napped() { const n = napped; napped = false; return n; }
export function gc_serial_wake() { if (live) live({ wake: true }); }
export function gc_serial_drop(answers) { if (live) live({ drop: answers }); }
export function gc_serial_on_hide(bytes) { onHide = bytes.length ? Uint8Array.from(bytes) : null; }
export function gc_serial_on_gone(bytes) { onGone = bytes.length ? Uint8Array.from(bytes) : null; }
export function gc_serial_held_on_hide() { const h = heldOnHide; heldOnHide = false; return h; }
export function gc_serial_close() {
  gen++; state = ""; onHide = onGone = null; inbox = [];
  const l = live;
  live = null;
  if (l) shut(l);
}
"#)]
extern "C" {
    fn gc_serial_supported() -> bool;
    fn gc_serial_state() -> String;
    fn gc_serial_open(baud: u32, hardware: bool, worker: bool);
    fn gc_serial_pace(cap: u32);
    fn gc_serial_waiting() -> u32;
    fn gc_serial_clear();
    fn gc_serial_drop(answers: bool);
    fn gc_serial_wake();
    fn gc_serial_napped() -> bool;
    fn gc_serial_reopen() -> bool;
    fn gc_serial_take() -> Vec<u8>;
    fn gc_serial_write(bytes: &[u8]) -> bool;
    fn gc_serial_close();
    fn gc_serial_on_hide(bytes: &[u8]);
    fn gc_serial_on_gone(bytes: &[u8]);
    fn gc_serial_held_on_hide() -> bool;
}

pub fn supported() -> bool {
    gc_serial_supported()
}

/// Shows the browser's device chooser and opens the picked port.
pub fn open(baud: u32) {
    gc_serial_open(baud, false, false);
}
/// `open` with RTS / CTS hardware flow control (a Ruida's FTDI port, as the desktop opens it)
pub fn open_hardware_flow(baud: u32) {
    gc_serial_open(baud, true, false);
}
/// `open` in a worker where the browser can (else in the page), for `pace`.
pub fn open_paced(baud: u32) {
    gc_serial_open(baud, false, true);
}
/// From now on at most `cap` bytes of whole lines wait unanswered (GRBL: 127; 1 = a line at a time), the next going out as
/// soon as an ok is in, whatever the page's frames do; 0 = bytes pass straight on. Starts the count again.
pub fn pace(cap: usize) {
    gc_serial_pace(cap as u32);
}
/// true once when the last `held_on_hide` was a sleep: the job's lines wait, and what is written now goes ahead of them.
pub fn slept() -> bool {
    gc_serial_napped()
}
/// Resume after `held_on_hide`: the lines held since the computer slept go out again (GRBL's `~` does it too).
pub fn go_on() {
    gc_serial_wake();
}
/// Forget the lines still waiting for `pace` (and, with `answers`, the controller's outstanding answers); after a refused
/// line nothing goes out until this.
pub fn drop_queued(answers: bool) {
    gc_serial_drop(answers);
}

/// Bytes written that the port hasn't taken yet (a port opened in the page; 0 for `open_paced`): a long job is handed over
/// bit by bit, so a Stop doesn't wait behind it.
pub fn waiting() -> usize {
    gc_serial_waiting() as usize
}
/// Throw away what is written but not sent; what is written next goes out right after.
pub fn clear() {
    gc_serial_clear();
}

/// The last opened port again, without the chooser, once it is back (a board that restarts when opened shows up as a
/// new device); false when nothing was opened yet. `state()` reports it like `open`.
pub fn reopen() -> bool {
    gc_serial_reopen()
}

pub enum State {
    Opening,
    /// open; the device description
    Open(String),
    Cancelled,
    /// failed to open, or the device went away
    Failed(String),
}

pub fn state() -> State {
    let s = gc_serial_state();
    if let Some(d) = s.strip_prefix("open:") {
        State::Open(d.to_string())
    } else if s == "cancelled" {
        State::Cancelled
    } else if let Some(e) = s.strip_prefix("error: ").or_else(|| s.strip_prefix("lost: ")) {
        State::Failed(e.to_string())
    } else {
        State::Opening
    }
}

pub fn take() -> Vec<u8> {
    gc_serial_take()
}

pub fn write(bytes: &[u8]) -> bool {
    gc_serial_write(bytes)
}

pub fn close() {
    gc_serial_close();
}

/// Bytes the page writes by itself the moment it is hidden (a hidden tab gets no frames to keep a job fed); empty = none.
pub fn on_hide(bytes: &[u8]) {
    gc_serial_on_hide(bytes);
}
/// Bytes the page writes by itself when it goes away (closed, reloaded, another address); empty = none. Best effort: the
/// browser may be gone before the port has taken them.
pub fn on_gone(bytes: &[u8]) {
    gc_serial_on_gone(bytes);
}
/// true once after the page wrote the `on_hide` bytes (hidden, or a paced job when the computer woke from sleep)
pub fn held_on_hide() -> bool {
    gc_serial_held_on_hide()
}
