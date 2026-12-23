// Serves the mobile front end with a stand-in back end, no Rust needed.
// MOBILE_ROOT: the apps/mobile folder to serve (forward slashes);
// STANDIN: the stand-in file of this folder to use; APP_PORT: the port.
import { readFileSync } from "node:fs";
import { createRequire } from "node:module";
import { dirname } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

const HERE = dirname(fileURLToPath(import.meta.url)).replaceAll("\\", "/");
const MOBILE = process.env.MOBILE_ROOT;
if (!MOBILE) throw new Error("set MOBILE_ROOT to the apps/mobile folder to serve");
const STANDIN = process.env.STANDIN ?? "standin.js";
const load = createRequire(`${MOBILE}/package.json`);
const { svelte } = await import(pathToFileURL(load.resolve("@sveltejs/vite-plugin-svelte")).href);

export default {
  root: MOBILE,
  configFile: false,
  cacheDir: `${HERE}/cache-${process.env.APP_PORT ?? 1460}`,
  plugins: [
    svelte(),
    {
      name: "standin",
      configureServer(server) {
        server.middlewares.use("/__standin.js", (_request, response) => {
          response.setHeader("Content-Type", "text/javascript");
          response.end(readFileSync(`${HERE}/${STANDIN}`));
        });
        server.middlewares.use("/__fonts/", (request, response) => {
          response.setHeader("Content-Type", "font/ttf");
          response.end(readFileSync(`${MOBILE}/../../crates/kadr-render/assets/fonts/${request.url.replace(/^\//, "").replace(/[^\w.-]/g, "")}`));
        });
      },
      transformIndexHtml: () => [{ tag: "script", attrs: { src: "/__standin.js" }, injectTo: "head-prepend" }],
    },
  ],
  tsconfig: `${MOBILE}/tsconfig.json`,
  resolve: { tsconfigPaths: true },
  server: {
    port: Number(process.env.APP_PORT ?? 1460),
    strictPort: true,
    host: "127.0.0.1",
    watch: { ignored: ["**/src-tauri/**"] },
    fs: { allow: [MOBILE, `${MOBILE}/../desktop/src/lib`, HERE] },
  },
};
