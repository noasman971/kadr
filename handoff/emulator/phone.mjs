// Drives the Kadr app of an emulator: real touch events through DevTools, the
// page's own state (window.kadrEditor), and whole-screen pictures through adb.
import { execFileSync } from "node:child_process";
import { writeFileSync } from "node:fs";

const ADB = `${process.env.LOCALAPPDATA}/Android/Sdk/platform-tools/adb.exe`;
const SERIAL = process.env.KADR_SERIAL ?? "emulator-5566";
if (!/^emulator-\d+$/.test(SERIAL) || SERIAL === "emulator-5554") {
  // They change the open project, saved at once, and the device's settings.
  throw new Error(`these checks only run on an emulator of your own, not on ${SERIAL}`);
}
const PORT = Number(process.env.KADR_DEVTOOLS_PORT ?? 9366);
const SHOTS = process.env.KADR_SHOTS ?? ".";
/** The project the checks open when none is: a file name of the app's list of projects. */
export const PROJECT = process.env.KADR_PROJECT ?? "test.kadr";

export const wait = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
export const adb = (...args) => execFileSync(ADB, ["-s", SERIAL, ...args], { encoding: "utf8", maxBuffer: 1 << 28 });

/** A picture of the whole screen, canvases included, half size. */
export function shot(name) {
  const png = execFileSync(ADB, ["-s", SERIAL, "exec-out", "screencap", "-p"], { maxBuffer: 1 << 28 });
  writeFileSync(`${SHOTS}/${name}.png`, png);
  return `${SHOTS}/${name}.png`;
}

export async function connect() {
  const pid = adb("shell", "pidof", "org.kadr.mobile").trim();
  adb("forward", `tcp:${PORT}`, `localabstract:webview_devtools_remote_${pid}`);
  const targets = await (await fetch(`http://127.0.0.1:${PORT}/json`)).json();
  const socket = new WebSocket(targets.find((target) => target.type === "page").webSocketDebuggerUrl);
  await new Promise((resolve, reject) => ((socket.onopen = resolve), (socket.onerror = reject)));
  let id = 1;
  const waiting = new Map();
  const errors = [];
  socket.onmessage = (event) => {
    const message = JSON.parse(event.data);
    if (message.method === "Runtime.exceptionThrown") {
      const details = message.params.exceptionDetails;
      errors.push(details.exception?.description ?? details.text);
    }
    if (message.method === "Runtime.consoleAPICalled" && message.params.type === "error") {
      errors.push("console: " + message.params.args.map((a) => a.value ?? a.description).join(" "));
    }
    waiting.get(message.id)?.(message);
    waiting.delete(message.id);
  };
  const send = (method, params = {}) =>
    new Promise((resolve) => {
      waiting.set(id, resolve);
      socket.send(JSON.stringify({ id: id++, method, params }));
    });
  await send("Runtime.enable");

  /** The value of an expression in the page; throws what the page throws. */
  const run = async (expression) => {
    const { result } = await send("Runtime.evaluate", { expression, awaitPromise: true, returnByValue: true });
    if (result?.exceptionDetails) {
      throw new Error(result.exceptionDetails.exception?.description ?? result.exceptionDetails.text);
    }
    return result?.result?.value;
  };
  const touch = (type, points) =>
    send("Input.dispatchTouchEvent", { type, touchPoints: points.map((p, i) => ({ x: p.x, y: p.y, id: p.id ?? i })) });
  /** Where an element is; `find` is a selector, or `=Text` for a button's exact label or words. */
  const place = async (find, inside = "body") => {
    const element = find.startsWith("=")
      ? `[...document.querySelector(${JSON.stringify(inside)}).querySelectorAll("button,[role=button],[role=tab],[role=slider]")].find((b) => [b.getAttribute("aria-label"), b.innerText].some((t) => t?.trim().replace(/\\s+/g, " ") === ${JSON.stringify(find.slice(1))}))`
      : `document.querySelector(${JSON.stringify(find)})`;
    const box = await run(`(() => { const e = ${element}; if (!e) return null; e.scrollIntoView({ block: "nearest", inline: "nearest" });
      const r = e.getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2, left: r.left, top: r.top, width: r.width, height: r.height, disabled: e.disabled === true }; })()`);
    if (!box) throw new Error(`nothing matches ${find}`);
    return box;
  };
  const tapAt = async (point) => {
    await touch("touchStart", [point]);
    await wait(40);
    await touch("touchEnd", []);
  };
  const tap = async (find, inside) => tapAt(await place(find, inside));
  /** One finger from a point to another, in small steps like a real one. */
  const drag = async (from, to, { steps = 14, holdMs = 0, pauseMs = 16, lift = true } = {}) => {
    await touch("touchStart", [from]);
    await wait(holdMs);
    for (let step = 1; step <= steps; step += 1) {
      const t = step / steps;
      await touch("touchMove", [{ x: from.x + (to.x - from.x) * t, y: from.y + (to.y - from.y) * t }]);
      await wait(pauseMs);
    }
    if (lift) await touch("touchEnd", []);
  };
  /** Two fingers around a point, from one distance and angle to another. */
  const pinch = async (centre, from, to, { steps = 14 } = {}) => {
    const fingers = (distance, degrees) => {
      const angle = (degrees * Math.PI) / 180;
      const dx = (Math.cos(angle) * distance) / 2, dy = (Math.sin(angle) * distance) / 2;
      return [{ x: centre.x - dx, y: centre.y - dy, id: 0 }, { x: centre.x + dx, y: centre.y + dy, id: 1 }];
    };
    await touch("touchStart", fingers(from.distance, from.degrees ?? 0));
    for (let step = 1; step <= steps; step += 1) {
      const t = step / steps;
      await touch("touchMove", fingers(from.distance + (to.distance - from.distance) * t, (from.degrees ?? 0) + ((to.degrees ?? 0) - (from.degrees ?? 0)) * t));
      await wait(16);
    }
    await touch("touchEnd", []);
  };
  /** Waits until an expression is true in the page. */
  const until = async (expression, timeoutMs = 15_000) => {
    const end = performance.now() + timeoutMs;
    while (performance.now() < end) {
      if (await run(`!!(${expression})`).catch(() => false)) return true;
      await wait(100);
    }
    throw new Error(`never true: ${expression}`);
  };
  const labels = () =>
    run(`[...document.querySelectorAll("button,[role=tab],[role=slider],input")].filter((b) => b.offsetParent || b.getClientRects().length).map((b) => (b.getAttribute("aria-label") ?? b.innerText).trim().replace(/\\s+/g, " ") + (b.disabled ? " (off)" : "")).filter(Boolean)`);
  return { send, run, touch, place, tap, tapAt, drag, pinch, until, labels, errors, close: () => socket.close() };
}

/** Runs one named check and says what happened, without stopping the others. */
export async function check(name, body) {
  const start = performance.now();
  try {
    const said = await body();
    console.log(`OK    ${name}${said ? `: ${typeof said === "string" ? said : JSON.stringify(said)}` : ""} (${Math.round(performance.now() - start)} ms)`);
    return true;
  } catch (error) {
    console.log(`WRONG ${name}: ${error.message.split("\n").slice(0, 3).join(" | ")}`);
    return false;
  }
}
