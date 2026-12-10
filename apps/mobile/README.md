# Kadr mobile app

The start of Kadr's mobile app (phase 9): a [Tauri 2](https://tauri.app) app for
Android, with a Svelte 5 + TypeScript front end (`src/`) and a Rust back end, the
crate `kadr-mobile` (`src-tauri/`), which runs the engine with the phone's own codecs
(MediaCodec). Package `org.kadr.mobile`, Android 9 (API 28) and later.

**Today it is the trial** that decided the mobile interface stays on Tauri
([decision 0044](../../docs/decisions/0044-mobile-interface-in-tauri.md)), and it
grows into the mobile editor: it opens a video as a one-clip project and shows the engine's preview frames, with
play/pause, a scrub bar, a timeline strip that zooms with two fingers, and a
*Measure* button that times every frame. How to build it, run it and read its
measurements: [docs/android.md](../../docs/android.md), "Tauri app (trial)".

## Layout

- `src/`: the touch interface. It reuses the desktop app's frame decoder, WebGL YUV
  renderer, time helpers, icons and colour tokens, imported as `$desktop/...`
  (`tsconfig.json`'s `paths`), not copied.
- `src-tauri/`: the back end (`kadr-mobile`), and `gen/android`, the Android Studio
  project Tauri generated (`tauri android init`), kept in the repository. Its own
  `.gitignore` files leave out build outputs, `local.properties`, the copied
  `jniLibs` and keystores.

## Run it

On a phone or the emulator, measured, in one command from the repository root:

```powershell
./scripts/run-android-trial.ps1 -Serial emulator-5560
```

On the computer (FFmpeg instead of MediaCodec, to compare and to work on the
interface; its videos are in the app's local data folder, `trial`, or the folder
named by `KADR_MOBILE_TRIAL_FOLDER`):

```powershell
npm ci
npm run tauri dev
```

The development server uses port 1421 (the desktop app's uses 1420).

## Check it

```powershell
npm run check
npm test
npm run build
```

The Rust side is checked with the rest of the workspace (`cargo clippy --workspace
--all-targets -- -D warnings`, `cargo test -p kadr-mobile`).
