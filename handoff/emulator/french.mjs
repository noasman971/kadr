import { PROJECT, adb, connect, shot, wait } from "./phone.mjs";
const p = await connect(); const E = "window.kadrEditor"; const S = 705_600_000;
const close = () => p.run(`document.querySelectorAll(".sheet button.close").forEach((b) => b.click())`);
const overflow = () => p.run(`[...document.querySelectorAll("button, h2, label, p, span")].filter((e) => e.offsetParent && e.scrollWidth > e.clientWidth + 1 && getComputedStyle(e).overflow !== "visible" && e.clientWidth > 0).map((e) => e.innerText.trim().slice(0, 40)).filter(Boolean).slice(0, 8)`);
if (!(await p.run(`!!${E}.view`))) { await p.run(`${E}.openProject(${JSON.stringify(PROJECT)})`); await wait(2500); }
const main = await p.run(`${E}.view.tracks.filter((t) => t.kind === "video").sort((a, b) => b.clips.length - a.clips.length)[0].clips.slice(0, 2).map((c) => ({ id: c.id, start: c.startTicks }))`);
await p.run(`${E}.seek(${main[1].start + S})`); await p.run(`${E}.select(${main[1].id})`); await wait(1200); shot("fr-clip"); console.log("clip", await overflow());
for (const [name, open] of [["speed", `${E}.settings.open("speed", ${main[1].id})`], ["sound", `${E}.settings.open("sound", ${main[1].id})`], ["picture", `${E}.picture.open()`], ["format", `${E}.format.open()`], ["transition", `${E}.transition.openForClip(${main[1].id})`], ["export", `${E}.chooseExport()`], ["text", `${E}.title.openNewTitle()`]]) {
  try { await p.run(`(async () => { ${open}; })()`); await wait(1800); shot(`fr-${name}`); console.log(name, JSON.stringify(await overflow())); } catch (e) { console.log(name, String(e).slice(0, 120)); }
  await close(); await wait(600);
}
console.log(p.errors.join("\n")); p.close(); process.exit(0);
