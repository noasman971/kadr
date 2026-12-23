import { connect, shot, wait } from "./phone.mjs";
const p = await connect(); const E = "window.kadrEditor";
await p.tap("=Export").catch((e) => console.log(e.message)); await wait(200);
await p.run(`${E}.select(null)`); await wait(1500);
const names = () => p.labels().then((l) => l.map((x) => x.text ?? x.label ?? x).filter(Boolean).slice(-14));
console.log(JSON.stringify(await names()).slice(0, 400));
await p.tap("=Sound only"); await wait(1200); shot("mp3-panel"); console.log(await p.run(`document.querySelector(".sheet")?.innerText.replace(/\\n/g, " | ").slice(0, 300)`));
await p.run(`[...document.querySelectorAll(".sheet button")].filter((b) => /^Export/.test(b.innerText.trim())).at(-1).click()`);
for (let i = 0; i < 60; i++) { await wait(1000); const s = await p.run(`JSON.stringify(${E}.exportState ?? null)`); if (/finished|failed/.test(s)) { console.log(s.slice(0, 500)); break; } if (i === 59) console.log("no end", s); }
shot("mp3-done"); console.log("errors", p.errors.join("\n")); p.close(); process.exit(0);
