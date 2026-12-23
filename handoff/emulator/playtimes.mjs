// What Play waits for: each request to the engine, when asked and when answered (ms after the tap).
import { connect, wait } from "./phone.mjs";
const p = await connect(); const E = "window.kadrEditor"; const S = 705_600_000;
await p.run(`(() => { if (window.__log) return; window.__log = []; const f = window.fetch; window.fetch = async (...a) => { const e = { u: String(a[0]?.url ?? a[0]).replace(/^https?:\\/\\//, "").slice(0, 90), s: performance.now() }; window.__log.push(e); const r = await f(...a); const b = r.arrayBuffer.bind(r); r.arrayBuffer = async () => { const x = await b(); e.d = performance.now(); e.n = x.byteLength; return x; }; return r; }; })()`);
for (const at of process.argv.slice(2).map(Number)) {
  await p.run(`(${E}.pause(), ${E}.seek(${Math.round(at * 30)} * ${S / 30}))`); await wait(3000);
  await p.run(`(window.__log.length = 0, window.__t = performance.now())`); await p.tap("=Play"); await wait(6000);
  const rows = await p.run(`window.__log.slice(0, 16).map((e) => [Math.round(e.s - __t), e.d ? Math.round(e.d - __t) : null, e.n, e.u])`); console.log(`--- play at ${at}`); for (const r of rows) console.log(r.join("  "));
}
await p.run(`${E}.pause()`); p.close(); process.exit(0);
