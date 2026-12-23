// Opens my mock-up in a window of its own, then closes my older tabs (port 1461 only).
const { webSocketDebuggerUrl } = await (await fetch("http://127.0.0.1:9555/json/version")).json();
const old = (await (await fetch("http://127.0.0.1:9555/json")).json()).filter((t) => t.type === "page" && t.url.includes("127.0.0.1:1461/"));
const socket = new WebSocket(webSocketDebuggerUrl);
await new Promise((r) => (socket.onopen = r));
let id = 0; const waiting = new Map();
socket.onmessage = (m) => { const d = JSON.parse(m.data); if (d.id) waiting.get(d.id)?.(d); };
const send = (method, params = {}) => new Promise((r) => { id += 1; waiting.set(id, r); socket.send(JSON.stringify({ id, method, params })); });
console.log(JSON.stringify(await send("Target.createTarget", { url: "http://127.0.0.1:1461/?bare", newWindow: true, width: 412, height: 915 })));
for (const tab of old) console.log("closed", tab.url, JSON.stringify(await send("Target.closeTarget", { targetId: tab.id })));
process.exit(0);
