// Opens every tool's sheet, one picture each, and says what went wrong.
import { PROJECT, adb, check, connect, shot, wait } from "./phone.mjs";
const p = await connect(); const E = "window.kadrEditor"; const S = 705_600_000;
const back = async () => { adb("shell", "input", "keyevent", "KEYCODE_BACK"); await wait(700); };
const facts = () => p.run(`(() => { const e = ${E}; return { view: !!e.view, failure: e.failure, notice: e.notice, selected: e.selectedClipId, sheet: !!document.querySelector(".sheet"), at: Math.round(e.playheadTicks / ${S} * 100) / 100, playing: e.isPlaying }; })()`);
await p.run(`document.querySelectorAll(".sheet button.close").forEach((b) => b.click())`);
if (!(await p.run(`!!${E}.view && ${E}.view.tracks.some((t) => t.clips.length > 5)`))) {
  await p.run(`(async () => { if (${E}.view) await ${E}.closeProject(); await ${E}.openProject(${JSON.stringify(PROJECT)}); })()`); await wait(2500);
}
const main = await p.run(`${E}.view.tracks.find((t) => t.clips.length > 5).clips.map((c) => ({ id: c.id, start: c.startTicks }))`);
const only = process.argv.slice(2);
const steps = [
  ["Music", null], ["Subtitles", null], ["Blur", null], ["Colour", null], ["Look", null], ["Format", null],
  ...["Speed", "Sound", "Blur", "Colour", "Look", "Frame", "Background", "Replace", "Freeze frame"].map((t) => [t, main[1]]),
];
for (const [tool, clip] of steps) {
  const name = `tour-${clip ? "clip" : "all"}-${tool.toLowerCase().replace(" ", "-")}`;
  if (only.length && !only.includes(tool)) continue;
  if (["Replace", "Music"].includes(tool)) continue; // Android's own picker opens.
  await check(name, async () => {
    await p.run(`${E}.seek(${(clip?.start ?? 0) + S})`); await p.run(`${E}.select(${clip ? clip.id : null})`); await wait(700);
    await p.tap(`=${tool}`); await wait(1500);
    shot(name); const said = await facts(); await back(); await wait(200); await p.run(`${E}.select(null)`);
    if (said.failure) throw new Error(said.failure);
    return said;
  });
}
if (!only.length) await check("full screen", async () => { await p.tap("=Full screen"); await wait(1200); shot("tour-fullscreen"); await back(); return facts(); });
console.log("PAGE ERRORS", p.errors.slice(0, 6).join("\n")); p.close(); process.exit(0);
