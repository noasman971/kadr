// Vite builds the Svelte front end. Tauri loads it from the development server
// (`npm run tauri dev`) or from `dist/` once built (`tauri android build`).
import { svelte } from "@sveltejs/vite-plugin-svelte";
import { defineConfig } from "vitest/config";

// Tauri expects a fixed port, and fails if it is taken rather than moving on.
// The desktop app's server uses 1420: both can run at once.
const DEVELOPMENT_SERVER_PORT = 1421;

// The desktop app's front-end code that the mobile app shares (the frame
// decoder, the WebGL YUV renderer, time in ticks, the icons and colour tokens)
// is imported as `$desktop/...` (see `paths` in tsconfig.json), not copied.
const DESKTOP_LIBRARY = "../desktop/src/lib";

export default defineConfig({
  plugins: [svelte()],
  clearScreen: false,
  // One TypeScript configuration for every file, the shared desktop ones too
  // (whose own tsconfig.json needs the desktop app's node_modules), and its
  // `paths` resolve `$desktop/...`.
  tsconfig: "./tsconfig.json",
  resolve: {
    tsconfigPaths: true,
  },
  server: {
    port: DEVELOPMENT_SERVER_PORT,
    strictPort: true,
    watch: { ignored: ["**/src-tauri/**"] },
    fs: { allow: [".", DESKTOP_LIBRARY] },
  },
  build: {
    // Android's updatable System WebView and iOS's WKWebView are recent.
    target: "es2022",
    sourcemap: false,
  },
  test: {
    include: ["src/**/*.test.ts"],
  },
});
