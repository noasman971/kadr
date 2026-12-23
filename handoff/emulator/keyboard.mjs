import { connect, shot, wait, adb } from "./phone.mjs";
const p = await connect();
if (!(await p.run(`!!window.kadrEditor.view`))) { const projects = await p.run(`window.kadrEditor.projects.map((x) => x.fileName)`); console.log(projects); await p.run(`window.kadrEditor.openProject(${JSON.stringify(projects.at(-1))})`); await wait(2500); }
await p.tap("=Text"); await wait(1500);
const field = await p.place(".sheet input, .sheet textarea"); await p.tapAt(field); await wait(2500);
console.log(await p.run(`JSON.stringify({ inner: innerHeight, visual: visualViewport.height, offset: visualViewport.offsetTop, focus: document.activeElement.tagName })`));
shot("keyboard"); console.log(adb("shell", "dumpsys", "input_method").match(/mInputShown=\w+/)?.[0]); console.log(p.errors.join("\n")); p.close(); process.exit(0);
