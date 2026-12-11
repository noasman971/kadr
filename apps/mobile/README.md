# Kadr mobile app

The start of Kadr's mobile app (phase 9): a [Tauri 2](https://tauri.app) app for
Android, with a Svelte 5 + TypeScript front end (`src/`) and a Rust back end, the
crate `kadr-mobile` (`src-tauri/`), which runs the engine with the phone's own codecs
(MediaCodec). Package `org.kadr.mobile`, Android 9 (API 28) and later.

**Today it is the mobile editor's first slice**
([decision 0047](../../docs/decisions/0047-mobile-editor-first-slice.md)): the
projects; a new project from a video picked on the phone
([decision 0048](../../docs/decisions/0048-phone-videos-copied-into-the-app-folder.md));
the preview, a touch timeline, split, trim, delete, undo and redo, the project
saved after every change; and an MP4 export. The trial that decided the mobile
interface stays on Tauri
([decision 0044](../../docs/decisions/0044-mobile-interface-in-tauri.md)) is its
*Measure* screen, which times every frame. How to build it, try it and measure it:
[docs/android.md](../../docs/android.md), "Mobile editor" and "Tauri app
(trial)".

## Layout

- `src/`: the touch interface. It reuses the desktop app's view types, frame
  decoder, WebGL YUV renderer, time helpers, texts, icons and colour tokens,
  imported as `$desktop/...` (`tsconfig.json`'s `paths`), not copied. The editor's
  state is `src/lib/state/editorSession.svelte.ts`, the trial's
  `trialSession.svelte.ts`.
- `src-tauri/`: the back end (`kadr-mobile`), on the desktop's editing layer
  (`kadr-app-backend`), and `gen/android`, the Android Studio project Tauri
  generated (`tauri android init`), kept in the repository, with the app's own
  Kotlin plugin for the photo picker (`MediaPickerPlugin.kt`). Its own
  `.gitignore` files leave out build outputs, `local.properties`, the copied
  `jniLibs` and keystores.

## Run it

On a phone or the emulator, measured, in one command from the repository root:

```powershell
./scripts/run-android-trial.ps1 -Serial emulator-5560
```

On the computer (FFmpeg instead of MediaCodec, to compare and to work on the
interface): projects start from the videos of the `Media` folder in the app's
local data folder (or the folder named by `KADR_MOBILE_APP_FOLDER`), and the
trial's videos are in its `trial` folder (or `KADR_MOBILE_TRIAL_FOLDER`):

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
