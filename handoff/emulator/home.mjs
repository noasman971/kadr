import { connect, shot, wait } from "./phone.mjs";
const p = await connect(); await wait(500);
console.log(JSON.stringify(await p.labels())); console.log(await p.run(`document.body.innerText.slice(0,600)`)); shot(process.argv[2] ?? "home");
console.log(p.errors.join("\n")); p.close(); process.exit(0);
