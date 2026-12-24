// The browser's safety copy after the whole browser is killed (gcarve-ui recover.rs): draws in the built web app, waits for the
// copy, kills Chrome, starts it again. Small and over 5 MB, three times each, about 3 minutes. Needs build-web.sh and Chrome:
//   node recover-kill-test.mjs        2026-12-24: the old way (localStorage) lost 2 of 3 small ones and had no big one
import fs from "fs"; import http from "http"; import { spawn, execSync } from "child_process"; import path from "path"; import os from "os";
const D = path.join(import.meta.dirname, "web/dist"), wait = ms => new Promise(r => setTimeout(r, ms));
const T = { ".html": "text/html", ".js": "text/javascript", ".wasm": "application/wasm" };
const srv = http.createServer((q, s) => { let p = path.join(D, decodeURIComponent(q.url.split("?")[0]).replace(/^\/app/, "")); if (p.endsWith("/")) p += "index.html"; fs.readFile(p, (e, b) => { s.writeHead(e ? 404 : 200, { "content-type": T[path.extname(p)] || "application/octet-stream" }); s.end(b); }); }).listen(18192, "127.0.0.1");
// the showcase with a picture that makes it bigger than localStorage holds
function big_tlp() {
  const d = JSON.parse(fs.readFileSync(path.join(import.meta.dirname, "../../samples/showcase.tlp"), "utf8"));
  d.pictures = [{ sheet: 0, x: 0, y: 0, w: 1, h: 1, opacity: 0.5, data: Buffer.alloc(6_500_000, "GCarve").toString("base64") }];
  return Buffer.from(JSON.stringify(d)).toString("base64");
}
async function start(prof, url) {
  const ch = spawn("/Applications/Google Chrome.app/Contents/MacOS/Google Chrome", ["--headless=new", "--no-first-run", "--disable-extensions", "--user-data-dir=" + prof, "--enable-unsafe-swiftshader", "--use-angle=swiftshader", "--ignore-gpu-blocklist", "--remote-debugging-port=0", "about:blank"], { stdio: ["ignore", "ignore", "pipe"], detached: true });
  const ws0 = await new Promise(r => ch.stderr.on("data", d => { const m = /ws:\/\/\S+/.exec(d); if (m) r(m[0]); })); const port = new URL(ws0).port;
  const t = (await (await fetch(`http://127.0.0.1:${port}/json`)).json()).find(t => t.type === "page"); const ws = new WebSocket(t.webSocketDebuggerUrl); await new Promise(r => ws.onopen = r);
  let id = 0; const w = {}; ws.onmessage = e => { const m = JSON.parse(e.data); if (w[m.id]) w[m.id](m.result || m.error); };
  const cdp = (method, params = {}) => new Promise(r => { w[++id] = r; ws.send(JSON.stringify({ id, method, params })); });
  const ev = async x => (await cdp("Runtime.evaluate", { expression: x, awaitPromise: true, returnByValue: true })).result?.value;
  await cdp("Emulation.setDeviceMetricsOverride", { width: 1200, height: 800, deviceScaleFactor: 1, mobile: false }); await cdp("Page.navigate", { url }); await wait(9000);
  return { ch, cdp, ev };
}
const kept = `(async () => { const l = localStorage.getItem("gcarve.recover"); const d = await new Promise(r => { const o = indexedDB.open("gcarve-recovery"); o.onupgradeneeded = () => o.transaction.abort(); o.onerror = () => r(null); o.onsuccess = () => { const c = o.result.transaction("copies").objectStore("copies").get("recover"); c.onsuccess = () => { o.result.close(); r(c.result ?? null); }; c.onerror = () => r(null); }; }); return JSON.stringify([l ? l.length : 0, d ? d.length : 0]); })()`;
const url = "http://localhost:18192/app/"; let lost = 0;
for (const big of [false, true]) for (let k = 0; k < 3; k++) {
  const prof = fs.mkdtempSync(os.tmpdir() + "/gcarve-kill-");
  let c = await start(prof, url);
  if (big) await c.ev(`(async () => { const b = await (await fetch("data:application/json;base64," + ${JSON.stringify(big_tlp())})).blob(); const t = new DataTransfer(); t.items.add(new File([b], "big.tlp")); const el = document.getElementById("gcarve"); for (const n of ["dragenter", "dragover", "drop"]) { el.dispatchEvent(new DragEvent(n, { bubbles: true, cancelable: true, dataTransfer: t })); } })()`);
  else await c.cdp("Input.dispatchKeyEvent", { type: "keyDown", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
  await wait(big ? 6000 : 500);
  const m = (type, x, y) => c.cdp("Input.dispatchMouseEvent", { type, x, y, button: "left", buttons: type === "mouseReleased" ? 0 : 1, clickCount: 1 });
  for (const type of ["keyDown", "keyUp"]) await c.cdp("Input.dispatchKeyEvent", { type, key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
  await wait(500); await c.cdp("Input.dispatchMouseEvent", { type: "mouseMoved", x: 870, y: 135 }); await wait(200); await m("mousePressed", 870, 135); await m("mouseReleased", 870, 135); await wait(300);
  await c.cdp("Input.dispatchMouseEvent", { type: "mouseMoved", x: 18, y: 188 }); await wait(200); await m("mousePressed", 18, 188); await m("mouseReleased", 18, 188); await wait(400);
  await c.cdp("Input.dispatchMouseEvent", { type: "mouseMoved", x: 760, y: 620 }); await wait(200); await m("mousePressed", 760, 620); for (let i = 1; i < 6; i++) { await c.cdp("Input.dispatchMouseEvent", { type: "mouseMoved", x: 760 + i * 10, y: 620 + i * 10, button: "left", buttons: 1 }); await wait(60); } await m("mouseReleased", 810, 670);
  await wait(big ? 6500 : 4200); const before = await c.ev(kept);
  process.kill(-c.ch.pid, "SIGKILL"); await wait(1200);
  c = await start(prof, url); const after = await c.ev(kept);
  console.log(big ? "9 MB" : "small", "kept [localStorage, IndexedDB]", before, "after the kill", after); if (before !== after || !/[1-9]/.test(after)) lost++;
  process.kill(-c.ch.pid, "SIGKILL"); await wait(800); fs.rmSync(prof, { recursive: true, force: true });
}
console.log(lost ? `FAILED: ${lost} of 6 copies lost` : "OK: every copy was there again"); srv.close(); process.exit(lost ? 1 : 0);
