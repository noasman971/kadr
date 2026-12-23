// A 90 s MP3 under the clips: its waveform, and how soon Play starts from the middle.
import { check, connect, shot, wait } from "./phone.mjs";
const p = await connect(); const E = "window.kadrEditor"; const S = 705_600_000;
await p.run(`document.querySelectorAll(".sheet button.close").forEach((b) => b.click())`); await p.run(`${E}.pause()`);
await check("add a 90 s song", async () => {
  const v = await p.run(`(async () => { const e = ${E}; const r = await window.__TAURI_INTERNALS__.invoke("add_media_files", { fileNames: ["song.mp3"], placement: { kind: "at", trackId: null, startTicks: 0 }, openingIdentity: e.view.openingIdentity }).catch((x) => ({ error: JSON.stringify(x) })); return r.error ?? r.outcome ?? Object.keys(r); })()`);
  return v;
});
await wait(1500); await p.run(`(async () => { const n = ${E}.view.name; await ${E}.closeProject(); await ${E}.openProject(n + ".kadr"); })()`); await wait(2500); shot("sound-lane");
for (const at of [0, 12.3, 25]) await check(`play at ${at} s`, async () => {
  await p.run(`${E}.seek(${Math.round(at * 30)} * ${S / 30})`); await wait(900); const t = performance.now(); await p.tap("=Play");
  await p.until(`${E}.playheadTicks > ${at * S + S / 5}`, 15000); const first = Math.round(performance.now() - t); await wait(3000);
  const said = await p.run(`({ at: ${E}.playheadTicks / ${S}, playing: ${E}.isPlaying, failure: ${E}.failure, sound: ${E}.lastPlayback?.hadSound, failures: ${E}.lastPlayback?.record.failures, skipped: ${E}.lastPlayback?.record.skippedFrameIndices?.length })`); await p.run(`${E}.pause()`); return { first, ...said };
});
console.log("PAGE ERRORS", p.errors.slice(0, 6).join("\n")); p.close(); process.exit(0);
