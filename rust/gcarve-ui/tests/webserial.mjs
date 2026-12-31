// The Web Serial engine (src/webserial.rs, its inline JS) against a fake port that behaves like Chrome's: a Stop still
// reaches the machine when the port is closed right after it, and a device that takes nothing doesn't keep the port open.
// Run: node webserial.mjs [other webserial.rs]   (smoke-web.sh does, before every web deploy)
import fs from "fs";
import assert from "assert";
// a serial port that behaves like Chrome's: an 8 KB pipe to the wire, drain on writer.close(), flush on abort, "already open"
class FakePort {
  constructor(o = {}) { Object.assign(this, { silent: false, rate: 11520, wire: [], pipe: [], opened: 0, isOpen: false, log: [], onByte: null }, o); }
  getInfo() { return { usbVendorId: 0x1a86, usbProductId: this.pid || 0x7523 }; }
  async open(o) {
    this.log.push([performance.now(), "open"]);
    if (this.isOpen) throw new DOMException("Failed to execute 'open' on 'SerialPort': The port is already open.", "InvalidStateError");
    this.isOpen = true; this.opened++; this.size = o.bufferSize || 255; this.pipe = []; this._w = null;
    const me = this; this.credit = 0; let t0 = performance.now();
    this.readable = new ReadableStream({ start(c) { me.rc = c; }, cancel() { me.rc = null; } });
    this.timer = setInterval(() => {
      const t = performance.now(); this.credit = Math.min(this.rate, this.credit + (t - t0) * this.rate / 1000); t0 = t;
      while (!this.silent && this.pipe.length && this.credit >= 1) { this.credit--; const b = this.pipe.shift(); this.wire.push([t, b]); if (this.onByte) this.onByte(b, this); }
      if (!this.pipe.length) this.credit = Math.min(this.credit, 20);
    }, 2);
  }
  say(s) { if (this.rc) this.rc.enqueue(new TextEncoder().encode(s)); }
  get writable() {
    if (!this.isOpen) return null;
    if (!this._w) {
      const me = this, wait = ms => new Promise(r => setTimeout(r, ms));
      this._w = new WritableStream({
        async write(chunk, c) {
          for (const b of chunk) {
            while (me.pipe.length >= me.size) { if (c.signal.aborted) throw c.signal.reason || new Error("aborted"); await wait(2); }
            me.pipe.push(b);
          }
        },
        async close() { me.log.push([performance.now(), "drain"]); while (me.pipe.length) await wait(2); me._w = null; },
        abort() { me.pipe = []; me._w = null; },
      });
    }
    return this._w;
  }
  async close() {
    const w = this._w;
    if (this.readable.locked || (w && w.locked)) throw new TypeError("Cannot close a locked stream");
    try { await this.readable.cancel(); } catch (_) {}
    if (w) await w.abort().catch(() => {});
    clearInterval(this.timer); this.isOpen = false; this.log.push([performance.now(), "closed"]);
  }
}
const js = fs.readFileSync(process.argv[2] || new URL("../src/webserial.rs", import.meta.url), "utf8").split('inline_js = r#"')[1].split('"#)]')[0];
globalThis.document = new EventTarget();
globalThis.dispatchEvent = () => {};
const page = new EventTarget();
globalThis.addEventListener = page.addEventListener.bind(page);
let port;
Object.defineProperty(globalThis, "navigator", { value: { serial: { requestPort: async () => port, getPorts: async () => [port] } }, configurable: true });
const m = await import("data:text/javascript," + encodeURIComponent(js));
const wait = ms => new Promise(r => setTimeout(r, ms));
const until = async (f, ms) => { for (const t = performance.now(); !f() && performance.now() - t < ms;) await wait(5); return f(); };
const open = async () => { m.gc_serial_open(115200, false, false); await until(() => m.gc_serial_state() !== "opening", 7000); return m.gc_serial_state(); };
const closed = () => until(() => !port.isOpen, 1500);
const got = b => port.wire.some(x => x[1] === b);

// a device that takes nothing, its pipe nearly empty or full: closed soon, and it opens again
for (const n of [1, 20000]) {
  port = new FakePort({ silent: true });
  await open();
  m.gc_serial_write(new Array(n).fill(24));
  m.gc_serial_close();
  assert(await closed(), `silent device, ${n} bytes waiting: the port stayed open`);
  assert.match(await open(), /^open:/);
  m.gc_serial_close();
  await closed();
}
// Stop, then Disconnect, behind all GRBL's buffer holds, at 115200 and at 9600 baud
for (const rate of [11520, 960]) {
  port = new FakePort({ rate });
  await open();
  m.gc_serial_write([...new Array(128).fill(65), 33]);
  m.gc_serial_write([24]);
  m.gc_serial_close();
  assert(await closed());
  assert(got(33) && got(24), `the Stop was lost at ${rate} bytes a second`);
}
// connecting again at once waits for the close, and the Stop still goes out
port = new FakePort();
await open();
m.gc_serial_write([33, 24]);
m.gc_serial_close();
assert.match(await open(), /^open:/);
assert(got(24));
// the browser asks "Leave this page?": the job is held while it does, and the app learns that it was
port = new FakePort();
await open();
m.gc_serial_on_hide([33]);
page.dispatchEvent(new Event("beforeunload"));
assert(await until(() => got(33), 500), "the job ran on behind the browser's question");
assert(m.gc_serial_held_on_hide() && !m.gc_serial_held_on_hide());
m.gc_serial_on_hide([]);
port.wire = [];
page.dispatchEvent(new Event("beforeunload"));
await wait(100);
assert(!got(33) && !m.gc_serial_held_on_hide(), "nothing ran, nothing to hold");
m.gc_serial_close();
await closed();
// the tab closes: hold and reset go out ahead of the rest of the job, while something moves or turns and only then
for (const paced of [false, true]) {
  port = new FakePort();
  await open();
  if (paced) m.gc_serial_pace(127);
  m.gc_serial_on_gone([33, 24]);
  m.gc_serial_write([...new Array(20).fill(65), 10]);
  page.dispatchEvent(new Event("pagehide"));
  assert(await until(() => got(24) && (paced || got(33)), 500) /* paced: a reset throws away what waits, the hold too */, `closing the tab sent no stop (paced ${paced})`);
  port.wire = [];
  m.gc_serial_on_gone([]);
  page.dispatchEvent(new Event("pagehide"));
  await wait(100);
  assert(!got(24), "a machine at rest was reset");
  m.gc_serial_close();
  await closed();
}
console.log("web serial OK");
process.exit(0);
