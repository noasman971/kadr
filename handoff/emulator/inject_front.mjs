// Shows a freshly built front end in the installed app without rebuilding the
// APK: reloads the page, empties it, then runs the new build's CSS and code in
// it. The engine (frames, commands) is still the app's. Until the next reload.
// Usage: node inject_front.mjs <port> <dist folder>
import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";

const [port, dist] = process.argv.slice(2);
setTimeout(() => (console.log("TIMED OUT"), process.exit(2)), 60_000);
const assets = join(dist, "assets");
const names = readdirSync(assets);
const scripts = names.filter((name) => name.endsWith(".js"));
if (scripts.length !== 1) throw new Error(`one script expected, not ${scripts}`);
const code = readFileSync(join(assets, scripts[0]), "utf8").replace(/export\s*\{[^}]*\};?\s*$/, "");
const css = names.filter((name) => name.endsWith(".css")).map((name) => readFileSync(join(assets, name), "utf8")).join("\n");

const targets = await (await fetch(`http://127.0.0.1:${port}/json`)).json();
const socket = new WebSocket(targets.find((target) => target.type === "page").webSocketDebuggerUrl);
await new Promise((resolve, reject) => ((socket.onopen = resolve), (socket.onerror = reject)));
let nextId = 1;
const waiting = new Map();
socket.onmessage = (event) => {
  const message = JSON.parse(event.data);
  waiting.get(message.id)?.(message);
  waiting.delete(message.id);
};
const send = (method, params = {}) =>
  new Promise((resolve) => {
    waiting.set(nextId, resolve);
    socket.send(JSON.stringify({ id: nextId++, method, params }));
  });
async function evaluate(expression) {
  const message = await send("Runtime.evaluate", { expression, awaitPromise: true, returnByValue: true });
  if (message.result?.exceptionDetails) throw new Error(JSON.stringify(message.result.exceptionDetails).slice(0, 700));
  return message.result?.result?.value;
}
const pause = (milliseconds) => new Promise((resolve) => setTimeout(resolve, milliseconds));
await evaluate(`(async () => { if (window.kadrEditor?.view) await window.kadrEditor.closeProject(); })()`);
await send("Page.reload", { ignoreCache: true });
await pause(1500);
for (let tries = 0; tries < 100 && !(await evaluate(`window.kadrEditor !== undefined && document.querySelector(".home") !== null`)); tries++) await pause(200);
await evaluate(`(() => {
  document.querySelectorAll('link[rel="stylesheet"], style').forEach((element) => element.remove());
  document.getElementById("app").replaceChildren();
  window.kadrEditor = undefined;
  const sheet = new CSSStyleSheet();
  sheet.replaceSync(${JSON.stringify(css)});
  document.adoptedStyleSheets = [sheet];
})()`);
await evaluate(`(() => {${code}\n})()`);
await pause(800);
console.log(await evaluate(`JSON.stringify({ theme: document.documentElement.dataset.theme, editor: window.kadrEditor !== undefined, home: document.querySelector(".home .cover") !== null })`));
socket.close();
process.exit(0);
