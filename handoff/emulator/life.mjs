// Android's life around the app: settings changed, page made again, app left, screen kept on.
import { adb, check, connect, shot, wait } from "./phone.mjs";
let p = await connect(); const E = "window.kadrEditor"; const S = 705_600_000;
const view = () => p.run(`(() => { const e = ${E}; return { name: e.view?.name, clips: e.view?.tracks.map((t) => t.clips.length), failure: e.failure, notice: e.notice, w: innerWidth }; })()`);
/** Whether the app keeps the screen on, read with DevTools away: a connected DevTools keeps it on itself. */
const screenOn = async () => {
  p.close(); await wait(1500);
  const isOn = keepsScreenOn();
  p = await connect();
  return isOn;
};
const keepsScreenOn = () => /KEEP_SCREEN_ON/.test(adb("shell", "dumpsys", "window", "windows").split("org.kadr.mobile/org.kadr.mobile.MainActivity")[1]?.slice(0, 1500) ?? "");
const letters = adb("shell", "settings", "get", "system", "font_scale").trim();
const density = adb("shell", "wm", "density").match(/Override density: (\d+)/)?.[1];
/** Puts the device's settings back as they were found, even when a check stops halfway. */
const putBack = () => {
  if (letters === "null") adb("shell", "settings", "delete", "system", "font_scale");
  else adb("shell", "settings", "put", "system", "font_scale", letters);
  adb("shell", "wm", "density", density ?? "reset");
};
process.on("exit", putBack);
await p.run(`window.__sameLifeMark = 1`);
await check("Bigger letters keep the page and the project", async () => {
  adb("shell", "settings", "put", "system", "font_scale", "1.3"); await wait(3000);
  const same = await p.run(`window.__sameLifeMark === 1`); const v = await view(); shot("life-font");
  putBack(); await wait(2000);
  if (!same || !v.clips) throw new Error(JSON.stringify({ same, v })); return v;
});
await check("Another display size keeps the page", async () => {
  adb("shell", "wm", "density", "480"); await wait(3500);
  const same = await p.run(`window.__sameLifeMark === 1`); const v = await view(); shot("life-density");
  putBack(); await wait(3000);
  if (!same || !v.clips) throw new Error(JSON.stringify({ same, v })); return v;
});
await check("The screen may turn off at rest, stays on while playing", async () => {
  const rest = await screenOn(); await p.run(`${E}.seek(0)`); await wait(500); await p.tap("=Play"); await wait(3500); const playing = await screenOn(); await p.tap("=Pause"); await wait(1200); const after = await screenOn();
  if (rest || !playing || after) throw new Error(JSON.stringify({ rest, playing, after })); return { rest, playing, after };
});
await check("A page that starts again shows the project", async () => {
  await p.send("Page.reload", { ignoreCache: true }); await wait(4000); const v = await view(); shot("life-reload");
  if (!v.clips) throw new Error(JSON.stringify(v)); return v;
});
await check("Leaving with Home and coming back", async () => {
  adb("shell", "input", "keyevent", "KEYCODE_HOME"); await wait(2500); adb("shell", "am", "start", "-n", "org.kadr.mobile/.MainActivity"); await wait(2000); await p.run(`${E}.seek(${3 * S})`); await wait(1500);
  const v = await view(); if (!v.clips || v.failure) throw new Error(JSON.stringify(v)); return v;
});
console.log("PAGE ERRORS", p.errors.slice(0, 6).join("\n")); p.close(); process.exit(0);
