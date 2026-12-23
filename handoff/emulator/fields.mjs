// The two other sheets with a text field: the project's name, a cue's words. With the keyboard up.
import { PROJECT, adb, check, connect, shot, wait } from "./phone.mjs";
const p = await connect(); const E = "window.kadrEditor"; const S = 705_600_000;
const back = async () => { adb("shell", "input", "keyevent", "KEYCODE_BACK"); await wait(900); };
const boxes = (find) => p.run(`(() => { const r = document.querySelector(${JSON.stringify(find)})?.getBoundingClientRect(); return r && { top: Math.round(r.top), bottom: Math.round(r.bottom), keyboard: window.KadrScreenEdges?.heights(), inner: innerHeight }; })()`);
await check("rename", async () => {
  if (await p.run(`!!${E}.view`)) { await p.run(`${E}.closeProject()`); await wait(1500); }
  await p.tap('[aria-label^="Rename or delete"]'); await wait(1000); const f = await p.place(".sheet input"); await p.tapAt(f); await wait(2200); shot("field-rename");
  adb("shell", "input", "text", "2"); await wait(600); const said = await boxes(".sheet"); await back(); await back(); return said;
});
await check("cue", async () => {
  await p.run(`${E}.openProject(${JSON.stringify(PROJECT)})`); await wait(2500); await p.run(`${E}.seek(${2 * S})`); await wait(500);
  await p.tap("=Subtitles"); await wait(1200); await p.tap("=Add a subtitle here"); await wait(2500); shot("field-cue");
  console.log(JSON.stringify(await p.run(`({ words: ${E}.cueWords, selected: ${E}.selectedClipId, notice: ${E}.notice, failure: ${E}.failure, covered: getComputedStyle(document.querySelector(".sheet") ?? document.body).getPropertyValue("--covered") })`)));
  const said = await boxes(".sheet"); await back(); await back(); return said;
});
console.log("PAGE ERRORS", p.errors.slice(0, 6).join("\n")); p.close(); process.exit(0);
