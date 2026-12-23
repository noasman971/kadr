import { connect, shot, wait } from "./phone.mjs";
const [find, name, ms] = process.argv.slice(2);
const p = await connect(); await p.tap(find); await wait(Number(ms ?? 2500)); shot(name); console.log(p.errors.join("\n")); p.close(); process.exit(0);
