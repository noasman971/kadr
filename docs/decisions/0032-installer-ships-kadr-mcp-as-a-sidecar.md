# 0032. The installer ships `kadr-mcp` as a Tauri sidecar, added only when packaging

- Status: Accepted
- Date: 2026-12-10

## Context

The *Connect to Claude* screen (decision [0031](0031-claude-access-settings-file.md))
writes Claude Desktop's configuration with the path of `kadr-mcp`, which it looks for
next to the app's own program. The installer did not ship `kadr-mcp`: after a normal
install, the screen said it was missing, and people had to build it from the sources.

Tauri 2 ships another program with the app as a **sidecar**: `bundle.externalBin`
names `binaries/kadr-mcp`, the file must be `binaries/kadr-mcp-<target triple>` (with
`.exe` on Windows) next to the configuration, and the installers put it next to the
app's program **without the triple** (`kadr-mcp.exe` beside `kadr.exe` on Windows).

The catch: `tauri-build`, the desktop crate's build script, reads the configuration
and **copies every sidecar into the build folder when the crate compiles**, and fails
when one is missing. `kadr-mcp` is built from the same workspace, so it does not exist
before the first build. Platform files (`tauri.windows.conf.json`) are read by the
build script too.

## Options considered

1. **`externalBin` in `tauri.conf.json`, every build makes `kadr-mcp` first**:
   `cargo build --workspace`, clippy, the tests, `cargo doc`, CI and `tauri dev` all
   break on a fresh checkout until someone builds `kadr-mcp` in release and copies it
   by hand. CI would pay a second release build on every job.
2. **`externalBin` in `tauri.conf.json` with a placeholder file** (committed, or
   written by `build.rs`): plain builds work, but an installer made without the real
   program ships the placeholder, and a build script writing into the source folder
   is surprising.
3. **`bundle.resources`** pointing at `target/release/kadr-mcp.exe`: the same check
   when compiling, and the build folder is machine-local (each checkout's
   `.cargo/config.toml`), so no path in the configuration can name it.
4. **A configuration used only to package**, `src-tauri/tauri.bundle.conf.json`,
   merged by `npm run package` (`tauri build --config …`). It adds `externalBin` and a
   `beforeBuildCommand` that builds the front end and runs
   `scripts/prepare-kadr-mcp-sidecar.mjs`: it builds `kadr-mcp` for Tauri's target and
   profile (`TAURI_ENV_TARGET_TRIPLE`, `TAURI_ENV_DEBUG`), takes the program's path
   from cargo's messages (the build folder is wherever the machine puts it), and
   copies it to `src-tauri/binaries/kadr-mcp-<target triple>[.exe]`, which git
   ignores. Only that command needs the file, and it makes it itself.

## Decision

Option 4. The app keeps looking for `kadr-mcp` next to its own program
(`claude_setup.rs`), under the installed name, without the triple.

## Consequences

- `cargo` commands, CI and `npm run tauri dev` are unchanged and never need a built
  `kadr-mcp`. In development, `cargo build --workspace` (or `-p kadr-mcp`) puts it
  next to `target/debug/kadr.exe`, as before.
- **`npm run package` makes the installers.** `npm run tauri build` alone still makes
  some, without `kadr-mcp` (the screen then says it is missing): the docs only name
  `npm run package`.
- The app and `kadr-mcp` in an installer always come from the same sources, which the
  link between them requires (decision
  [0071](0071-the-app-proves-itself-to-kadr-mcp.md)).
- While packaging, `tauri-build` replaces cargo's own `kadr-mcp` in the build folder
  with the sidecar (the same file). A `kadr-mcp` that Claude Desktop runs from that
  folder cannot be replaced, and the build fails: quit Claude Desktop first. Likewise,
  the installer cannot replace an installed `kadr-mcp.exe` while Claude Desktop runs
  it: quit Claude Desktop before updating Kadr.
- `kadr-mcp` needs the same FFmpeg DLLs as the app, found the same way (next to it or
  on the `PATH`); the installer does not ship FFmpeg yet. A Kadr packaged for other
  computers needs `GGML_NATIVE=OFF` for both programs (decision
  [0057](0057-automatic-subtitles-with-local-whisper.md)): the script builds with the
  environment it is given.
