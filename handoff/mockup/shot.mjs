// node shot.mjs <out.png> [step ...]: drives the mock-up in a headless Edge at a phone's size.
// Steps: url=<path>, tap=<text>, at=<x,y>, drag=<x1,y1,x2,y2>, hold=<x1,y1,x2,y2> (screenshot before lifting),
// wait=<ms>, js=<code>, shot=<file>, type=<text>
import { writeFileSync } from "node:fs";
const [out, ...steps] = process.argv.slice(2);
const port = 9555;
let targets = await (await fetch(`http://127.0.0.1:${port}/json`)).json();
const appPort = process.env.APP_PORT ?? "1460";
let page = targets.find((t) => t.type === "page" && t.url.includes(`127.0.0.1:${appPort}/`));
if (!page) page = await (await fetch(`http://127.0.0.1:${port}/json/new?http://127.0.0.1:${appPort}/`, { method: "PUT" })).json();
const socket = new WebSocket(page.webSocketDebuggerUrl);
await new Promise((r) => (socket.onopen = r));
let id = 0; const waiting = new Map();
const errors = [];
socket.onmessage = (m) => { const d = JSON.parse(m.data); if (d.id) { waiting.get(d.id)?.(d); waiting.delete(d.id); }
  else if (d.method === "Runtime.exceptionThrown") errors.push(d.params.exceptionDetails.exception?.description ?? d.params.exceptionDetails.text);
  else if (d.method === "Runtime.consoleAPICalled" && d.params.type === "error") errors.push(d.params.args.map((a) => a.value ?? a.description).join(" ")); };
const send = (method, params = {}) => new Promise((r) => { id += 1; waiting.set(id, r); socket.send(JSON.stringify({ id, method, params })); });
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
await send("Runtime.enable"); await send("Page.enable");
await send("Emulation.setDeviceMetricsOverride", { width: 412, height: 915, deviceScaleFactor: 2, mobile: true });
await send("Emulation.setTouchEmulationEnabled", { enabled: true });
const run = async (expression) => { const a = await send("Runtime.evaluate", { expression, awaitPromise: true, returnByValue: true });
  if (a.result.exceptionDetails) { console.log("JS ERROR", a.result.exceptionDetails.exception?.description); return undefined; } return a.result.result.value; };
const touch = (type, points) => send("Input.dispatchTouchEvent", { type, touchPoints: points.map(([x, y], i) => ({ x, y, id: i })) });
const shot = async (file) => { const a = await send("Page.captureScreenshot", { format: "png" }); writeFileSync(file, Buffer.from(a.result.data, "base64")); };
for (const step of steps) {
  const cut = step.indexOf("="); const kind = step.slice(0, cut); const value = step.slice(cut + 1);
  if (kind === "url") { await send("Page.navigate", { url: `http://127.0.0.1:${appPort}/${value}` }); await sleep(1800); }
  else if (kind === "wait") await sleep(Number(value));
  else if (kind === "js") { const v = await run(value); if (v !== undefined) console.log(JSON.stringify(v)); }
  else if (kind === "shot") await shot(value);
  else if (kind === "type") await send("Input.insertText", { text: value });
  else if (kind === "tap") {
    const find = () => run(`(() => { const w = ${JSON.stringify(value)}; const all = [...document.querySelectorAll('button,[role=button],[role=tab],[role=radio],label,input')].filter((e) => e.getClientRects().length).reverse(); const name = (e) => (e.getAttribute('aria-label') ?? e.textContent).trim(); const e = all.find((e) => name(e) === w) ?? all.find((e) => name(e).startsWith(w)) ?? all.find((e) => name(e).includes(w)); if (!e) return null; e.scrollIntoView({ block: 'nearest', inline: 'nearest' }); const b = e.getBoundingClientRect(); return [b.x + b.width / 2, b.y + b.height / 2]; })()`);
    let at = await find(); for (let i = 0; !at && i < 25; i += 1) { await sleep(200); at = await find(); }
    if (!at) { console.log("NOT FOUND", value); continue; }
    await touch("touchStart", [at]); await touch("touchEnd", []); await sleep(450);
  } else if (kind === "at") { const at = value.split(",").map(Number); await touch("touchStart", [at]); await sleep(30); await touch("touchEnd", []); await sleep(450); }
  else if (kind === "drag" || kind === "hold") { const [x1, y1, x2, y2] = value.split(",").map(Number); await touch("touchStart", [[x1, y1]]);
    for (let i = 1; i <= 20; i += 1) { await touch("touchMove", [[x1 + ((x2 - x1) * i) / 20, y1 + ((y2 - y1) * i) / 20]]); await sleep(12); }
    if (kind === "hold") await shot(out.replace(".png", "-held.png")); await touch("touchEnd", []); await sleep(400); }
}
await shot(out);
if (errors.length) console.log("ERRORS", errors.slice(0, 3).map((e) => String(e).slice(0, 300)).join("\n"));
socket.close();
