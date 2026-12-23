import { connect, shot, wait } from "./phone.mjs";
const p = await connect(); const E = "window.kadrEditor"; const S = 705600000;
const list = await p.run(`${E}.view.tracks.flatMap((t) => t.clips.map((c) => ({ id: c.id, kind: c.kind, start: c.startTicks })))`);
for (const c of list) {
  await p.run(`(${E}.seek(${c.start + S}), ${E}.select(${c.id}), 1)`); await wait(900);
  console.log(c.id, c.kind, "Freeze offered:", (await p.labels()).some((l) => (l.text ?? l.label ?? l) === "Freeze" || JSON.stringify(l).includes("Freeze")));
}
const v = list.find((c) => c.kind === "video");
await p.run(`(${E}.seek(${v.start + S}), ${E}.select(${v.id}), 1)`); await wait(900);
await p.tap("=Freeze frame"); await wait(2500); shot("freeze");
console.log(await p.run(`JSON.stringify({ clips: ${E}.view.tracks.map((t) => t.clips.map((c) => [c.kind, +(c.startTicks/${S}).toFixed(2), +(c.durationTicks/${S}).toFixed(2)])), failure: ${E}.failure, notice: ${E}.notice })`));
console.log("errors", p.errors.join("\n")); p.close(); process.exit(0);
