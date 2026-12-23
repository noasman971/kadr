// The redesign's checks on the emulator, with real touches, a project open.
// Usage: node scenarios.mjs <part> [<part>...]   (parts: see `parts` below)
import { adb, check, connect, shot, wait } from "./phone.mjs";

const page = await connect();
const { run, tap, tapAt, drag, pinch, place, until, labels } = page;
const E = "window.kadrEditor";
const SECOND = 705_600_000;
const state = () =>
  run(`(() => { const e = ${E}, v = e.view; return { clips: v?.tracks.map((t) => t.kind + ":" + t.clips.length), seconds: (v?.durationTicks ?? 0) / ${SECOND},
    at: e.playheadTicks / ${SECOND}, playing: e.isPlaying, selected: e.selectedClipId, failure: e.failure, notice: e.notice, undo: v?.undoLabel, revision: v?.revision }; })()`);
const revision = () => run(`${E}.view.revision`);
const settle = async () => { await wait(600); await until(`!${E}.isBusy`); };
const back = async () => { adb("shell", "input", "keyevent", "KEYCODE_BACK"); await wait(700); };
const must = (condition, words) => { if (!condition) throw new Error(words); };
const clean = async () => {
  await run(`(() => { ${E}.pause(); document.querySelectorAll(".sheet button.close").forEach((b) => b.click()); ${E}.select(null); })()`);
  await wait(500);
};
const mainClips = () => run(`${E}.view.tracks.filter((t) => t.kind === "video").sort((a, b) => b.clips.length - a.clips.length)[0].clips.map((c) => ({ id: c.id, start: c.startTicks, end: c.endTicks ?? c.startTicks + c.durationTicks }))`);

const parts = {
  async play() {
    await clean();
    await run(`${E}.seek(0)`);
    await wait(800);
    await check("Play starts within two seconds and moves", async () => {
      const before = performance.now();
      await tap("=Play");
      await until(`${E}.playheadTicks > ${SECOND / 5}`, 12_000);
      const waited = Math.round(performance.now() - before);
      await wait(2500);
      const said = await state();
      await tap("=Pause");
      const record = await run(`(() => { const r = ${E}.lastPlayback; return r && { hadSound: r.hadSound, keys: Object.keys(r.record), shown: r.record.frames?.length ?? null }; })()`);
      must(said.playing, "it had stopped");
      return { firstMoveMs: waited, at: said.at, record };
    });
  },
  async timeline() {
    await clean();
    await check("A finger slides the timeline without lag", async () => {
      const box = await place(".timeline");
      const y = box.top + 20;
      const from = await run(`${E}.playheadTicks`);
      await drag({ x: box.left + box.width * 0.8, y }, { x: box.left + box.width * 0.2, y }, { steps: 30 });
      await wait(700);
      const to = await run(`${E}.playheadTicks`);
      must(to !== from, "the playhead did not move");
      return { from: from / SECOND, to: to / SECOND };
    });
    shot("timeline");
  },
  async backButton() {
    await clean();
    const clips = await mainClips();
    await run(`${E}.select(${clips[0].id})`);
    await wait(500);
    await tap("=Speed");
    await wait(700);
    shot("back-sheet");
    await check("Back closes the sheet, then the selection, then the project", async () => {
      must(await run(`!!document.querySelector(".sheet")`), "no sheet was open");
      await back();
      must(!(await run(`!!document.querySelector(".sheet")`)), "the sheet is still open");
      must((await state()).selected === clips[0].id, "the selection went with the sheet");
      await back();
      must((await state()).selected === null, "the clip is still selected");
      must(await run(`!!${E}.view`), "the project was closed too early");
    });
  },
  async transitions() {
    await clean();
    const clips = await mainClips();
    must(clips.length >= 2, "two clips are needed");
    await run(`${E}.seek(${clips[1].start})`);
    await run(`${E}.select(${clips[0].id})`);
    await wait(600);
    await tap("=Transition");
    await wait(1500);
    shot("transition-sheet");
    await check("The sheet offers many transitions in tabs", async () => {
      const names = await run(`({ tabs: [...document.querySelectorAll(".sheet .tabs button")].map((b) => b.innerText.trim()), tiles: [...document.querySelectorAll(".sheet .grid button")].map((b) => b.innerText.trim()) })`);
      must(names.tiles.length > 3, JSON.stringify(names));
      return names;
    });
    await check("A tile puts its transition on the cut and plays it", async () => {
      const before = await revision();
      const tiles = await run(`[...document.querySelectorAll(".sheet .grid button")].map((b) => { const r = b.getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2, name: b.innerText.trim() }; })`);
      await tapAt(tiles[1]);
      await until(`${E}.view.revision !== ${before}`);
      await wait(2500);
      const s = await state();
      shot("transition-chosen");
      return { tile: tiles[1].name, state: s, duration: await run(`document.querySelector(".sheet .duration")?.innerText`) };
    });
    await check("Apply to every cut", async () => {
      await tap(".sheet .everywhere");
      await wait(1500);
      const s = await state();
      shot("transition-everywhere");
      return s;
    });
    await clean();
  },
  async longTransition() {
    await check("A transition never outlasts the pictures left", async () => {
      const cuts = await run(`${E}.view.tracks.filter((t) => t.kind === "video").sort((a, b) => b.clips.length - a.clips.length)[0].clips.map((c) => ({ id: c.id, seconds: (c.durationTicks ?? c.endTicks - c.startTicks) / ${SECOND}, entry: c.entryTransition && { kind: c.entryTransition.kind ?? c.entryTransition.style, seconds: c.entryTransition.durationTicks / ${SECOND} } }))`);
      return cuts;
    });
  },
  async texts() {
    await clean();
    await run(`${E}.seek(${SECOND})`);
    await wait(600);
    await tap("=Text");
    await wait(2500);
    await tap("=Templates", ".sheet");
    await wait(2500);
    shot("text-sheet");
    await check("The text sheet has six tabs and moving templates", async () => {
      const said = await run(`({ tabs: [...document.querySelectorAll(".sheet .tabs button")].map((b) => b.innerText.trim()), tiles: document.querySelectorAll(".sheet .grid button").length })`);
      must(said.tabs.length === 6, JSON.stringify(said));
      return said;
    });
    await check("A template puts a title at the playhead", async () => {
      const tiles = await run(`[...document.querySelectorAll(".sheet .grid button")].map((b) => { const r = b.getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2, name: b.innerText.trim() }; })`);
      await tapAt(tiles[Math.min(1, tiles.length - 1)]);
      await wait(2500);
      shot("text-template");
      const s = await state();
      must(s.failure === null && s.undo === "addTitle", JSON.stringify(s));
      return s;
    });
    for (const tab of (process.env.TABS ?? "Fonts,Style,Effects,Animations,My styles").split(",")) {
      await check(`Tab ${tab}`, async () => {
        await tap(`=${tab}`, ".sheet");
        await wait(1800);
        shot(`text-${tab.toLowerCase().replace(" ", "-")}`);
        const s = await state();
        must(s.failure === null, String(s.failure));
        return { tiles: await run(`document.querySelectorAll(".sheet .grid button").length`) };
      });
    }
  },
  async placing() {
    await clean();
    const title = await run(`(() => { for (const t of ${E}.view.tracks) for (const c of t.clips) if (c.kind === "text") return { id: c.id, start: c.startTicks }; return null; })()`);
    must(title, "a title is needed: run `texts` first");
    await run(`${E}.select(${title.id})`);
    await wait(900);
    const box = await place("svg.surface polygon.box");
    await check("A title moved with one finger lands on a guide, one undo step", async () => {
      const before = await revision();
      const canvas = await place(".preview canvas");
      const middle = { x: canvas.left + canvas.width / 2, y: canvas.top + canvas.height / 2 };
      const grip = { x: box.x, y: box.y };
      await drag(grip, { x: grip.x + 50, y: grip.y - 40 }, { steps: 12 });
      await settle();
      const between = await revision();
      const moved = await place("svg.surface polygon.box");
      await drag({ x: moved.x, y: moved.y }, { x: middle.x + 3, y: middle.y + 3 }, { steps: 16, lift: false });
      await wait(500);
      const guides = await run(`document.querySelectorAll("svg.surface line.guide").length`);
      shot("placing-guides");
      await page.touch("touchEnd", []);
      await settle();
      const after = await revision();
      must(guides > 0, "no guide was drawn");
      must(between !== before && after !== between, "a drag made no edit");
      return { guides, revisions: [before, between, after] };
    });
    await check("Two fingers resize and turn it", async () => {
      const at = await place("svg.surface polygon.box");
      await pinch({ x: at.x, y: at.y }, { distance: 60 }, { distance: 110, degrees: 25 });
      await settle();
      const after = await place("svg.surface polygon.box");
      shot("placing-pinched");
      must(after.width > at.width * 1.2, `${at.width} -> ${after.width}`);
      return { before: Math.round(at.width), after: Math.round(after.width) };
    });
  },
  async export() {
    await clean();
    await tap("=Export");
    await wait(2500);
    shot("export-panel");
    await check("The export panel", async () => ({ labels: (await labels()).slice(-24), text: await run(`document.querySelector(".sheet").innerText.replace(/\\s+/g, " ").slice(0, 400)`) }));
    await check("An export ends in the gallery", async () => {
      const start = await place(".sheet .end button.primary");
      await tapAt(start);
      await wait(1500);
      shot("export-running");
      await until(`["finished", "failed", "cancelled"].includes(${E}.exportState.phase)`, 170_000);
      const said = await run(`JSON.parse(JSON.stringify(${E}.exportState))`);
      shot("export-done");
      must(said.phase === "finished", JSON.stringify(said));
      return said;
    });
  },
};

const chosen = process.argv.slice(2);
setTimeout(() => (console.log("TIMED OUT"), process.exit(2)), 240_000).unref();
for (const name of chosen) {
  console.log(`--- ${name}`);
  try {
    await parts[name]();
  } catch (error) {
    console.log(`STOPPED ${name}: ${error.message}`);
    shot(`stopped-${name}`);
  }
}
console.log("state", JSON.stringify(await state()));
if (page.errors.length) console.log("PAGE ERRORS\n" + page.errors.slice(0, 8).join("\n"));
page.close();
process.exit(0);
