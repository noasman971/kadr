# CLAUDE.md — working memory for Kadr

Read this first in every session. Keep it up to date: architecture changes, useful
commands, conventions, and every pitfall you hit.

## What Kadr is

A free, open source video editor in Rust (GPL-3.0-or-later). Two signature features:

1. **Driven from a Claude conversation through a local MCP server.** No Claude API, no
   API key: the user's Claude subscription is enough. Kadr never talks to Anthropic.
2. **Face blur by classic region tracking.** No AI, no neural network, no model file.

Desktop first (Windows priority), then Android with the same engine.

The full specification, in French, is [PROMPT_CLAUDE_CODE.md](PROMPT_CLAUDE_CODE.md).
It is the source of truth for scope, phases and rules.

## Current state

- **Phase 0 (foundations): done and validated**, tagged `v0.1.0`.
- **Phase 1 (data model): done and validated**, tagged `v0.2.0`.
- **Phase 2 (media and export): done and validated**, tagged `v0.3.0`.
- **Phase 3 (GPU rendering): done and validated**, tagged `v0.4.0` (PRs #3, #4, #5).
- **Phases 4 (face blur by tracking), 5 (MCP server) and 6 (desktop app): done**,
  tagged `v0.5.0`, `v0.6.0` and `v0.7.0` at the owner's request on 2026-11-27.
- **Phases 7 (blur and Claude in the app) and 8 (features) are in progress**, each in
  small PRs whose description starts with "Status for resuming". **Phase 8, part 2
  (8j–8q, CapCut-level features, the owner's request of 2026-12-10)** runs in
  parallel sessions, one pull request each: see docs/status.md, "Phase 8, part 2".
  **Phase 9 (Android) resumed at the owner's request on 2026-12-04**: 9a (the engine
  without FFmpeg, and since the phase 8 merge without speech recognition, decision
  0043) and 9b (the MediaCodec backend) are merged into `main` (#12), then 9c (the
  Tauri Android trial, `apps/mobile`, #39) and 9d (the engine's tests on the
  emulator, decision 0045, #42). After the trial on the owner's phone, the owner
  accepted decision 0044 on 2026-12-11: the mobile interface stays in Tauri, and
  Android needs faster jumps before scrubbing is smooth. 9e (proxies made with
  MediaCodec, decision 0046) does that on the emulator; the owner's phone is next.
  9f (decision 0047) turns the trial into the mobile editor: the shared editing
  layer (#54), then the editor's first slice (open a phone video, cut it by
  touch, export it), checked on the emulator. 9g (decision 0049) is its second
  slice: sound while playing, the export moved into the gallery and shared,
  thumbnails on the touch timeline, one pull request each. 9h (decisions 0125 and
  0126) brings speech recognition (whisper.cpp built with the NDK) and MP3 export
  (LAME compiled into Kadr) to Android, checked on the emulator; its second
  part gives the mobile editor an automatic subtitles sheet (asking before any
  model download) and an export of the sound alone in MP3. 9i shows the
  subtitle cues on the touch timeline, where they are moved, cut, deleted and
  their words changed. **9j–9r catch the mobile editor up with the computer**
  (the owner's request of 2026-12-21, docs/status.md "Phase 9"), one slice
  each: 9j the blur by tracking and tools that follow the selection (decision
  0140), then media and music, titles, sound and speed, picture,
  transitions, format and export, subtitles and automatic tools, keyframes
  and projects. 9s gives it one dark look (decision 0145). **9t redesigns it after
  the owner's trial of 2026-12-22**: several videos at once (0146), a calmer editor
  with guides and live edits (0147), HDR videos in their right colours (0072), many
  transitions (0154), rich text (0155), an export panel with stepped sliders; accepted
  on the owner's phone on 2026-12-23. 9u adds what they missed: clicks that are felt,
  edges that hold on the timeline (0148), the preview zoomed to place a blur (0149).
  Phase 10 (iOS) needs a Mac.
- **Speed work and the night's features (the owner's requests of 2026-12-24 and 25)**:
  exports, edits, reading, analyses and the phone made faster with the same results
  (decisions 0075 to 0079 and 0127); sound search, overlays on the phone, moving tiles
  and mouse placing on the computer, ready-made looks (0156 to 0159). The owner removes
  what they do not like: docs/status.md, "Resuming from 2026-12-25", lists each one.
- **[docs/status.md](docs/status.md) says where each phase stands, how to resume on
  another computer, and the prompt to start each session with: read it first.**
  Versions are tagged in phase order (`v0.8.0` = phase 7, `v0.9.0` = phase 8, …),
  each after the owner validates it.

## Decisions taken with the owner

- License: **GPL-3.0-or-later**.
- Language: **everything in English** (code, comments, docs, commit messages). The
  specification file stays in French.
- Git: own repository in this folder, public GitHub repository `noasman971/kadr`.
- Phase 0 was committed directly on `main` at the owner's request. Since phase 1, each
  phase goes on its own branch with a pull request (see
  [docs/contributing.md](docs/contributing.md)).
- **Merging (owner's instruction, 2026-11-26):** Claude merges the pull requests it
  opened while working with the owner, once CI is green and there is no conflict.
  Never merge pull requests from other contributors. Merging does not replace phase
  validation: at the end of a phase, still stop and wait for the owner's OK before
  tagging the version and starting the next phase. **Auto-merge (owner's
  instruction, 2026-12-10):** turn on GitHub auto-merge with a merge commit
  (`gh pr merge <n> --auto --merge`) on every pull request Claude opens, as soon as
  it is open, **without asking the owner**.
- **`main` is protected on GitHub** (owner's request, 2026-11-26), administrators
  included: pull request required (0 approvals), the six CI checks required
  ("Formatting", the three "Build, lint, test and docs (…)" jobs, "Test video fixtures
  can be generated", and since 2026-11-26 "Desktop front end (types, tests, build)"),
  conversations resolved, no force push, no deletion. Direct pushes
  to `main` are refused. If a CI job is renamed, update the required checks too
  (`gh api repos/noasman971/kadr/branches/main/protection`), or every PR will wait for
  a check that never runs. Tags can still be pushed.
- Architecture decisions are recorded in [docs/decisions/](docs/decisions/). While
  phases run in parallel, record numbers are reserved to avoid clashes: phase 4 uses
  0007–0009, phase 5 0010–0019, phase 6 0020–0029, phase 7 0030–0039, phase 9
  0040–0049, phase 8 0050–0059, phase 10 0060–0069, fixes outside a phase 0070–0079,
  phase 8 part 2 0080–0119 in blocks of five (8j 0080, 8k 0085, 8l 0090, 8m 0095,
  8n 0100, 8o 0105, 8p 0110, 8q 0115); phase 9h 0125–0129; the owner's
  requests of 2026-12-17 (blur by hand, blur speed) 0130–0139; the mobile
  catch-up (9j–9r, the owner's request of 2026-12-21) 0140–0159, the redesign of
  the phone's editor (9t) included: it took 0146, 0147, 0154 and 0155, and 0072 for
  the HDR colours. 0073 and 0074 are large videos on a phone. 0148 is the timeline's
  magnet and the vibrations, 0149 the blur's zoom. The speed work of 2026-12-24 took
  0075 to 0079 and 0127, the features of the night after 0156 to 0159: both blocks are
  full. 0160 is the export that copies what is not edited, 0161 the sound of a YouTube
  link, 0162 the same on the phone: the next record is 0163.

## Commands

```powershell
cargo build --workspace
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all --check
cargo doc --workspace --no-deps
powershell -ExecutionPolicy Bypass -File scripts/setup-windows.ps1
powershell -ExecutionPolicy Bypass -File scripts/generate-test-fixtures.ps1
# Android (docs/android.md): ANDROID_NDK_HOME set, cargo-ndk installed
cargo ndk --target arm64-v8a --platform 28 build -p kadr-core -p kadr-vision -p kadr-render -p kadr-media -p kadr-engine --no-default-features --features kadr-engine/mediacodec --lib
cargo test -p kadr-media --no-default-features --features mediacodec --lib
powershell -ExecutionPolicy Bypass -File scripts/run-android-tests.ps1 -Serial emulator-5560
# The Tauri Android trial (apps/mobile): build, sign, install, measure
powershell -ExecutionPolicy Bypass -File scripts/run-android-trial.ps1 -Serial emulator-5560
```

Desktop app, from `apps/desktop/` (Node.js 20.19+):

```powershell
npm ci
npm run tauri dev
npm run check
npm test
npm run package   # installers, with kadr-mcp next to the app (decision 0032)
```

End-of-phase checklist: build without warnings, clippy, fmt, tests, `cargo doc`, docs
updated, CHANGELOG updated, summary to the owner, **stop and wait for validation**.

## Architecture in one paragraph

`kadr-core` (data model, commands, undo, validation, `.kadr` file) has no Kadr
dependency; read [docs/data-model.md](docs/data-model.md) before changing it.
`kadr-media` exposes `MediaBackend` traits implemented with FFmpeg (MediaCodec later)
and the `VideoFrame` (YUV or RGBA) and colour-space types; `kadr-render` turns layers
into BT.709 YUV frames on the GPU (`wgpu`) or the CPU (reference); `kadr-vision`
(classic tracking) will do the face blur. `kadr-engine` is the only API interfaces
use (it re-exports the media backend types). `kadr-tools` defines the tools Claude can
call (`KadrToolbox::call_tool`, no MCP dependency); `kadr-mcp` serves them over stdio
with `rmcp`. Read [docs/mcp-server.md](docs/mcp-server.md) before changing a tool.
`kadr-app-link` is the local pipe through which `kadr-mcp` passes Claude's calls
to the open desktop app, which runs them on its own project (decision 0030).
`kadr-speech` recognises speech on the computer with whisper.cpp for automatic
subtitles (decision 0057). `kadr-cli` is for testing. The desktop app `apps/desktop` (Tauri 2) has a Svelte front
end and a Rust back end, the crate `kadr-desktop`, which owns the project and answers
with project views, frames and sound ([docs/desktop-app.md](docs/desktop-app.md)).
Its editing layer (the open project and its history, `EditRequest`, the project
view, export jobs, the playback sound, the picture threads) is the crate
`kadr-app-backend`, shared with the mobile app
(decision 0047); Claude's side of it and the automatic subtitles are its
`claude` and `speech` features: the desktop turns both on, the mobile app
`speech` only (decision 0125), with its models in the app's own folder.
The Android app `apps/mobile` (Tauri 2, crate `kadr-mobile`) is the mobile
editor's first slice (decision 0047: projects, the photo picker, a touch timeline,
split, trim, delete, export) on `kadr-app-backend`, with the phase 9 trial as its
*Measure* screen (docs/android.md, "Mobile editor"); its front end imports the
desktop's code as `$desktop/...`.
Details: [docs/architecture.md](docs/architecture.md).

## Conventions (short version — full version in docs/contributing.md)

- Clear, complete names: verb + object for functions (`split_clip_at_time`), domain
  nouns for types (`TimelineClip`), units in names when ambiguous (`duration_in_seconds`).
- `///` on every public item, `//!` at the top of every module. `missing_docs` is on.
- No `unwrap`/`expect` outside tests (clippy warns, CI fails on warnings).
- `unsafe` is denied workspace-wide; a crate needing FFI opts out explicitly with a
  justification.
- Short functions, named constants, strong types (`ClipId`, not `u64`).
- Timeline time is exact (integers / rationals), never `f64`.
- Conventional Commits: `feat(core): add command grouping for undo`.

## Pitfalls found so far

- **This folder sits inside another Git repository** (`Desktop/Project`, remote
  `CVGenerator`). Kadr has its own `.git`. Always run Git commands from inside
  `kadr/`, and never touch the parent repository.
- **Cargo warns about unused dependencies** (`cargo::unused_dependencies`, default since
  recent Cargo versions), and CI turns warnings into errors. Only declare a dependency
  when the crate actually uses it.
- In Git Bash, Rust tools live in `~/.cargo/bin`; a shell opened before installing
  rustup needs `export PATH="$HOME/.cargo/bin:$PATH"`.
- FFmpeg: the owner's machine has the Gyan **static** CLI (for scripts) and the BtbN
  **shared** 9.0 build (winget `BtbN.FFmpeg.GPL.Shared.9.0`) with `FFMPEG_DIR` set as a
  user variable. Git Bash sessions opened before that need `FFMPEG_DIR`,
  `LIBCLANG_PATH` and the BtbN `bin` folder exported by hand. `ffmpeg-next` 9.1
  supports FFmpeg up to 9.x; Kadr requires FFmpeg 7+ (channel layout API).
- `ffmpeg-next`'s scaler (`software::scaling::Context`) is **not `Send`**: video sources
  and export sinks live on the thread that created them (`VideoFrameSource` is not Send).
- Always set a packet duration when muxing MP4 video: without it the last frame gets a
  zero duration and is dropped by players (found by the round-trip test).
- The audio filter graph returns `Eof` once `atrim` has passed the end of the range:
  that is the normal end, not an error.
- FFmpeg's `avg_frame_rate` is wrong for short files (3600/119 for 4 s at 30 fps): probe
  uses the nominal `r_frame_rate` first.
- `atempo` (pitch-keeping speed change) shifts sounds by up to ~15 ms without drifting:
  sync tests use 20 ms tolerance with speed changes, 10 ms without.
- Export speed on the owner's laptop varies 2–3× between runs (power state). Measured
  per 1080p frame: YUV→RGBA 6 ms, RGBA→YUV 7 ms (swscale, single-threaded), CPU
  composite 5 ms (one-to-one) to 25 ms (scaled sources), decode 1 ms, QSV encode 1 ms.
  Phase 3a fixed it: YUV end to end + GPU compositing (see docs/rendering.md).
- `wgpu` 30 API notes: `Instance::new(InstanceDescriptor::new_without_display_handle())`
  (by value), `request_adapter`/`request_device` return `Result`,
  `PipelineLayoutDescriptor { bind_group_layouts: &[Some(&layout)], immediate_size }`,
  `RenderPassDescriptor` and `RenderPipelineDescriptor` need `multiview_mask: None`,
  `get_mapped_range()` returns a `Result`, `PollType::wait_indefinitely()`.
- GPU tests: `KADR_GPU_ADAPTER=software` forces WARP / lavapipe, `KADR_REQUIRE_GPU=1`
  turns "no GPU" into a failure. To check GPU vs CPU on a real export, compare both
  files with `ffmpeg -i a.mp4 -i b.mp4 -lavfi psnr -f null -` (47 dB today).
- GPU-vs-CPU test pictures: the GPU interpolates the half-size colour planes, the CPU
  reuses each 2 × 2 block, so a sharp edge between two very different colours (red
  and green, about 130 apart in V) puts 13 % of V values more than 10 apart with no
  bug at all. Make test edges sharp in brightness (compared at full resolution) and
  milder in colour, rather than loosening the shared thresholds.
- On the desktop PC (RTX 4060) and on the laptop (Intel Arc), WARP
  (`KADR_GPU_ADAPTER=software`) crashes with an access violation (`0xC0000005`) in
  many parallel runs of `gpu_matches_cpu`: `main`'s 7 tests 5 times in 8 on the
  laptop, phase 8c's 10 tests every time. `--test-threads=1` passes, the real GPUs
  never crash, and CI's WARP does not. Treat such a crash there as the machine's,
  after a single-threaded rerun.
  Since 2026-11-27 the tests of `gpu_matches_cpu.rs` render one at a time
  (`wait_for_a_turn_on_the_gpu`): the same crash had reached CI's Linux (lavapipe,
  `SIGSEGV`), on `main` too, and blocked every pull request. A new test file that
  renders on the GPU in several tests needs the same turn-taking: on 2026-12-04
  `effects_export.rs` crashed CI's Linux the same way, and it,
  `transitions_export.rs` and `subtitles_export.rs` take turns now. So does
  `kadr-mcp`'s `export_task.rs` (it crashed the same way later that day): its
  exports run on the server's threads, and the test thread holds the turn while
  it waits for them.
- **A test program must not exit while one of its threads still works in a
  native library.** On 2026-12-10 the `kadr-desktop` unit tests crashed CI's
  Linux job after every test had passed ("test result: ok", then SIGSEGV or
  SIGABRT about a second later; 5 runs in 230 when run alone). Each `AppState`
  they built started the preview thread, which opened a lavapipe device and
  compiled its shaders in the background, and the last tests ended before it
  did. The core dumps showed the main thread aborting in `exit()`, in libEGL's
  destructor (wgpu loads libEGL for its GL backend), while preview threads were
  still in `vkCreateDevice`, naga or `vkDestroyDevice`. Tests build the state
  with `AppState::for_tests` (CPU preview, no GPU), and the picture workers
  join their thread when dropped. A test that needs no GPU opens none, and one
  that starts a thread stops and joins it before it ends. To find such a crash,
  run the test program alone in a loop on CI with core dumps and read every
  thread's backtrace with gdb (the workflow is in the fix's pull request).
- Comparing with `main` by building an extracted copy with the same
  `CARGO_TARGET_DIR` overwrites the branch's artifacts (same package hash), and the
  branch's older source files then look up to date: cargo runs `main`'s test binary
  without a word. Touch the crate's sources afterwards, or use another target folder.
- Inter 4's variable font declares the family **"Inter Variable"**, not "Inter": a
  request for "Inter" silently fell back to Segoe UI until `text.rs` redirected it.
  `TextRasterizer::has_font_family` and a test now guard it. Look at rendered text
  (export a frame, extract it with ffmpeg) rather than trusting pixel counts alone.
- For visual checks, use detailed pictures (FFmpeg's `mandelbrot` source): blurring the
  flat colour bars of a test pattern only shows at their borders.
- Clippy 1.100 wants `as_chunks::<N>()` instead of `chunks_exact(N)` for constant sizes,
  and flags enum variants much larger than the others (box them).
- MCP over stdio: **never print to stdout** in `kadr-mcp` except protocol messages.
  The test `kadr-mcp/tests/stdio_binary.rs` runs the real binary and fails otherwise.
- `rmcp` 3.11: implement `ServerHandler::list_tools` / `call_tool` by hand (tools are
  defined in `kadr-tools`, not with `#[tool]` macros, see ADR 0010). Return tool
  failures as `CallToolResult::error`, never as `ErrorData`: clients hide protocol
  errors from the model. Do not implement `get_tool`: it turns on `rmcp`'s own
  argument validation, whose errors are less clear than ours.
- `schemars` keeps the line breaks of wrapped doc comments and puts the struct's doc
  in the schema: `catalog.rs` removes the root description and joins the lines.
- Tool parameter structs use `#[serde(deny_unknown_fields)]` so a misspelt argument
  is reported to Claude instead of silently ignored.
- Times shown to Claude are rounded to the microsecond; tools snap clip edges given
  within half a frame of another edge (`time_input::snap_to_nearby_clip_edge`), or a
  copied `1.999999` would overlap the previous clip by a fraction of a microsecond.
- `kadr-core` invariants: every command's `apply` must check everything **before** the
  first mutation, and `revert` must restore the project exactly (including the
  `IdAllocator`). The helper `commands::test_support::apply_and_check_revert` checks
  apply → revert → redo for any command: use it in every new command test.
- New validation rules go in `validation.rs` only, never scattered in commands.
- Snapshot tests (`insta`): after an intended change of the file format, regenerate with
  `$env:INSTA_UPDATE='always'; cargo test -p kadr-core` (PowerShell), then **review the
  `.snap` diff** before committing. In CI, a stale snapshot fails the build.
- Clippy's `allow-unwrap-in-tests` only covers `#[test]` functions: integration test
  files with helper functions carry `#![allow(clippy::unwrap_used, clippy::expect_used)]`
  with a comment explaining why.
- **CI's FFmpeg is a dated BtbN build** (`FFMPEG_BUILDS_URL` in `ci.yml`): their
  `latest` dropped 9.0 for 9.1 on 2026-11-30 and every pull request failed at
  "Install FFmpeg". Use the last build of a month (kept two years; 2026-10-31 goes
  away around October 2028) and change both variables together.
  macOS installs Homebrew's FFmpeg, which changes without notice: the build cache
  is keyed by its version, or a cached `ffmpeg-sys-next` links the old folder
  (`library 'avutil' not found`).
- **Phone videos** store lying pictures and a rotation (display matrix). The media
  backend applies it right after decoding (decision record 0070): every picture,
  size, crop and blur region above `kadr-media` is upright. Never use
  `decoder.width()` / `height()` as a picture size without `picture_orientation_of`.
  Open projects for an interface with `open_project_file`, not `load_project_file`,
  and open pictures that a project's crops or blurs apply to with
  `open_video_source_as_described`: an old project that could not be corrected gets
  its pictures lying, or its blurs would leave the faces they hide. Test with a
  rotated file: `phone_rotation.rs` (kadr-media, kadr-engine) writes the rotation
  into an MP4 header.
- **HDR videos become SDR in the decoder** (decision 0072): above `kadr-media` every
  video picture is SDR, and nothing there may read HDR tags. A new path that reads a
  backend's decoded frames must go through `dynamic_range` (FFmpeg:
  `colors_to_convert_of`), shrinking before converting, or HDR clips look filtered.
  To write an HDR test file with FFmpeg 9, tag it with the `setparams` filter: the
  output options alone lose the transfer curve, and the file tests nothing.
- **Disk:** each session's build folder (`C:/Users/noasman/kadr-build/<session>`)
  grows to 25–35 GB. Seven of them filled the desktop PC's 1 TB disk on 2026-11-27
  (link errors, then "no space left"). Delete the build folder of a finished
  session, with the owner's OK.
- **Parallel sessions:** each worktree has its own `target/`, so every session
  compiles the whole workspace. Five at once filled 32 GB of memory and made
  everything 10 to 20 times slower. Run two or three sessions at most, with
  `CARGO_BUILD_JOBS=4`.
- **Disk:** each session's build folder grows to 10–30 GB (debug, release, Tauri).
  On 2026-11-27 five of them filled the desktop PC's disk and builds failed with
  `link.exe` error 1318. **Delete a session's build folder (and its WebView2 data
  folder) as soon as its pull request is merged, without asking** (the owner's
  instruction of 2026-12-10), after checking that no process uses it; never one that
  a running session still needs, nor the main checkout's. On 2026-12-10 a session that runs the
  desktop app reached 40 GB in an hour. **On the desktop PC, build folders go on D:**
  (`D:/kadr-build/<session>`, the owner's choice of 2026-12-10, 220 GB free then):
  C: had under 17 GB left with three sessions building. **On the laptop too**
  (the owner's request of 2026-12-16): the main checkout builds in
  `D:/kadr-build/main` (its machine-local `.cargo/config.toml`), as should every
  session's build folder there (`D:/kadr-build/<session>`); its old `target/` on
  C: had reached 65 GB.
- **Repository inside OneDrive** (the desktop PC's `Bureau` folder): keep the build
  output out of it, or OneDrive syncs gigabytes and can lock files mid-build. Each
  checkout or worktree gets a machine-local `.cargo/config.toml` with
  `[build] target-dir = "<a folder outside OneDrive>"`, excluded from git through
  `.git/info/exclude` (shared by every worktree); never commit it.
- **Tools installed while the Claude app is open:** sessions inherit the app's old
  `PATH`. Until the app restarts, start build commands with
  `$env:Path = [Environment]::GetEnvironmentVariable('Path','Machine') + ';' + [Environment]::GetEnvironmentVariable('Path','User'); $env:FFMPEG_DIR = [Environment]::GetEnvironmentVariable('FFMPEG_DIR','User')`.
- **Tracking:** synthetic scenes are not enough. A real 1080p video
  (`scripts/generate-tracking-benchmark.ps1`, measured with the `track_video`
  example and `scripts/compare-tracking-with-truth.py`) showed drifts that every
  synthetic scenario missed, while the PSR stayed "confident". Measure changes there.
- Tracking, drift: a high PSR only means the filter found what it learnt. With
  MOSSE's usual learning rate (0.125) the region slid off a real video's object by
  2–4 px/s while every frame stayed "confident". The filter now learns at 0.02 and
  every confident frame is anchored to the selection's appearance (decision 0008):
  re-measure on the benchmark before touching either.
- Tracking speed (2026-12-17): the analysis runs both passes at once, each with
  its own decoding thread (`region_tracking/passes.rs`). Speed changes so far keep
  the tracks identical to the bit: check with `track_video`'s CSV of the old and
  new programs (`fc /b`), and keep sums in the same order (the batched NCC, the
  pyramid's halving). On the laptop, alternate the old and new programs in one
  sitting: other programs made it up to 7 times slower from one hour to the next.
- Tracking, size: MOSSE tried at several scales drifts (it learns the slightly wrong
  size every frame), and DSST on grey levels cannot see a zoom at all. The size comes
  from the optical flow points (Median Flow): see decision 0007 before changing it.
- Tracking, optical flow: on coarse pyramid levels a 15 × 15 window is larger than the
  region and follows the background. The coarsest level is limited by the region's
  size, and the search starts from the previous frame's motion.
- Halving an image by averaging 2 × 2 blocks aliases badly; the pyramid blurs with
  weights 1, 3, 3, 1 first.
- `rustfft`'s inverse transform is not normalised (results are N times larger).
- Tracked blur corrections: `TrackedBlur::region_at` at a sample's exact time takes
  the less sure of that sample and the next one. Code that needs a frame's own
  confidence (the correction merge) reads the sample itself.
- Tracked blurs have **boxes placed by hand** and **stretches without blur**
  (decision 0130), both in source time. `TrackedBlur::region_at` stays the
  tracker's path (the correction merge compares with it); draw and hide through
  `region_shown_at` / `hidden_area_at`, which apply them. A new way of changing a
  blur by hand goes through `TrackedBlur` methods (`with_hand_placed_box`,
  `shown_from`, `with_off_stretches_added`) and `ReplaceEffect`, never by editing
  `region_samples`, which only the analysis writes.
- A tracked blur holds its first or last sample's region on frames its clip shows
  past them (a transition set later beside the clip): those were never analysed.
  Show users and Claude `kadr_engine::tracked_blur_ranges_to_check` (lists them as
  lost), never `TrackedBlur::unsure_ranges` alone, and never treat `region_at`
  outside the samples as an answer (the correction merge does not). Draw and hide
  a frame with `TrackedBlur::region_shown_at` / `hidden_area_at` and the video's
  frame rate: lost outside the samples' frames, as the render does.
- Tool answers end with a "Meanwhile, in the background" text block when an analysis
  finished; tests that parse a tool's JSON details must not expect it (it is left out
  of `get_blur_status` answers).
- `cargo doc` runs with `-D warnings` in CI: public docs must not link to private
  modules (`[crate::optical_flow]`); name the file in backticks instead.
- Long Python patch scripts in a Bash heredoc can fail with "unexpected EOF": write
  the script to the scratchpad and run it from there. A heredoc also loses a
  backslash at the end of a line, which breaks Rust's `\` string continuations,
  and the Bash tool turns `\\` into `\` anywhere in a command, quoted heredocs
  included (a Python `b"\\xff"` became a raw byte, and a patch script with escapes
  silently did nothing): write such text and scripts with the Write or Edit tool.
- Since the desktop crate joined the workspace, its procedural macros enable more of
  `syn`, and a debug `bindgen` overflowed the 1 MB stack of Windows build scripts
  (`ffmpeg-sys-next`, `STATUS_STACK_OVERFLOW`). Build scripts are now compiled with
  `opt-level = 3` (`[profile.*.build-override]` in `Cargo.toml`): keep it.
- Tauri: synchronous commands run on the main thread and freeze the window; every
  command is `async`, and heavy work goes to `spawn_blocking` or a worker thread.
  Large data (frames, sound) is answered as `tauri::ipc::Response` bytes, never JSON.
- Tauri's `bundle.externalBin` is checked **when the desktop crate compiles**
  (`tauri-build` copies every sidecar into the build folder and fails on a missing
  one), and so are `tauri.windows.conf.json` and the other platform files. Keep
  `kadr-mcp`'s sidecar in `src-tauri/tauri.bundle.conf.json`, merged only by
  `npm run package` (decision 0032), or every `cargo` command and CI break on a
  fresh checkout. `npm run tauri build` alone makes installers without `kadr-mcp`.
- Tauri's file drop (`dragDropEnabled`, needed to get dropped file paths) disables
  HTML5 drag and drop inside the page on Windows: in-app drags (library → timeline,
  clips) use pointer events.
- `@lucide/svelte` (thousands of files) stalled `npm install` on a slow network; the
  few icons used are copied into `apps/desktop/src/lib/ui/icons.ts`.
- In Git Bash, `tasklist` can hang: use PowerShell's `Get-Process` to see running
  `cargo`/`rustc`. Several sessions building at once slow every build down a lot.
- `gh` sometimes fails with `Post "https://api.github.com/graphql": EOF`: retry; check
  with `gh pr view` whether the action went through before repeating it.
- Merging `origin/main` can put a CHANGELOG entry under the wrong version once a
  phase is tagged: check where each entry lands after a merge.
- Desktop app, interface size: the setting scales `body` with CSS `zoom`. Pointer
  positions and `getBoundingClientRect()` are then zoomed, element sizes and
  `scrollLeft` are not: turn pointer positions into timeline pixels with
  `pointerOffsetX` (`src/lib/ui/pointer.ts`), or seeks land 1.5 times too far at 150 %.
- CSS `repeat(0, …)` is invalid and drops the whole `grid-template-rows`: build the
  track list in code (an empty timeline had a 70 px ruler).
- Checking the running app from a script (DevTools port, faking the file dialog and
  file drops): see docs/desktop-app.md, "Driving the running app from a script".
  When another session's app is running, start yours on other ports **and** with
  its own `WEBVIEW2_USER_DATA_FOLDER`, or WebView2 fails with `0x8007139F`.
  After editing while it runs, restart the app before driving it again: `tauri
  dev` restarts it on a Rust edit, and after Vite's full reload (a `.ts` edit) a
  script's `import("/src/lib/state/editor.svelte.ts")` gets another copy of the
  module than the page's, so its edits never show (the page stays on the home
  screen).
- In scripts, `.picture` also matches the library's thumbnails: aim at the preview
  through `svg.surface` (the blur overlay) or `section.preview`.
- Claude's link to the app: tests must never reach a real Kadr open on the
  computer. `KadrMcpServer::new` is file mode only; the relay test and the stdio test
  use their own pipe (`KADR_APP_LINK_ADDRESS`), and link tests a `LinkEndpoint` whose
  key file is in a temporary folder, never `link_endpoint()` (the user's real key).
  Git Bash rewrites environment values like `\\.\pipe\…`: set that variable from
  PowerShell.
- The link is authenticated (decision 0071, link `PROTOCOL_VERSION` 2): `kadr-mcp`
  sends nothing until the app answers its challenge with the key in
  `%LOCALAPPDATA%\org.kadr.desktop\claude-link.key`. A `kadr-mcp` of another version
  than the app (an old build in Claude Desktop's configuration) runs every call on
  the file, with only an "update both" note: rebuild both together. Any change to
  the link's messages bumps `PROTOCOL_VERSION`.
- `cargo test -p kadr-app-link` silently skips `tests/round_trip.rs`, which needs the
  `server` feature: add `--all-features` (the workspace run gets it via `kadr-desktop`).
- A background analysis (Claude's blur, and any new one: stabilisation,
  transcription) records what it analysed when it starts and checks it when it
  lands: the project's opening (`EditableProject::opening_identity`, never the file
  path, which a rename changes) and what the clip shows (`kadr_engine::ClipFootage`,
  which a cut changes). Otherwise the result lands on a clip cut meanwhile or a
  reopened project. `ClipFootage::change_since` reports only what the analysis
  does not cover: handles that got shorter (a transition removed) are no change.
  A stabilisation also accepts `TransitionsChanged` (its path is by source time);
  a blur refuses it, or unanalysed handle frames would show the face.
- The app's own background analyses (blur, stabilisation, the automatic
  subtitles' transcription) each have a slot in `AppState`: a new one must be
  stopped in `AppState::stop_analyses_of_open_project` (closing or replacing the
  project, by the user or by Claude), and its front-end store must forget its clip
  on `editor.onProjectLeft` and number its analyses to ignore what a stopped one
  still sends. Stabilisation had neither, and showed the old project's progress on
  the new project's clip of the same id. A dialog listening to `onProjectLeft`
  stops listening when it closes (the function it returns). Replace or close the
  project first, then call the stop: a start that takes the project in between
  would otherwise see the old opening and run on.
- Desktop edits, undo and redo carry the view's `openingIdentity`, refused
  (`projectChanged`) when Claude opened another project meanwhile; a new edit-like
  command must carry it too. Claude's changes after the user switched project are
  refused once (`claude_link/project_switch.rs`), since its clip ids are the old
  project's.
- `open_project` only reads files but changes which project is open: hosts must not
  run it on a read-only snapshot (`KadrToolbox::only_reads_the_open_project`).
  Computer use may be refused; the script route needs no permission.
- Svelte components that close while a field is focused: WebView2 fires `blur` (and
  `change`, for an open colour picker) on the field **while it is being removed**, and
  by then the component's props may already be `undefined` or another item's. Handlers
  that commit on blur or change must not read props: `ClipInspector` keeps the clip's
  id and the project's `openingIdentity` from its creation (`untrack`), reads the
  clip's settings with `editor.clipOfOpening` and passes the opening to `editor.edit`
  (Claude may have opened another project, where the same id is another clip);
  `NumberField` compares the typed text with the value it had on focus, not with
  `value`. Every inspector section must do the same (the Blur and Subtitle sections
  did not, and lost values; the Transitions and Stabilise sections sent them to the
  other project's clip). Reproduce such bugs by dispatching the event from a
  patched `Element.prototype.remove` in the page (DevTools port).
- A focused field's `blur` comes after the `pointerdown` of the click that moves the
  focus, and the ruler and keyframe lanes seek on `pointerdown`: a value committed on
  blur uses the moment the field took the focus (`FocusedFieldMoment`), not the
  playhead.
- Svelte `{#each}` keys must be unique in every case: a duplicate throws
  `each_key_duplicate`, in production too, and the update is lost (two blurs unsure
  from the same tick did). Key by owner and index, not by a time.
- Editable number text must read back as the same number: `Intl` grouping turns 1200
  into "1,200" in English, which parses as 1.2. Use `formatEditableNumber` /
  `parseEditableNumber` (`src/lib/ui/numberText.ts`) for anything typed back.
- Colour LUTs on the GPU are `Rgba32Float` 3D textures, which are **not filterable**
  without the `FLOAT32_FILTERABLE` feature (WARP lacks it): the shader reads them with
  `textureLoad` and interpolates by hand, in the same order as the CPU. Keep it so,
  or the GPU and CPU colours drift apart.
- Every shortcut that copies pictures (the pass-through of a lone canvas-sized
  video, the CPU's opaque-row copy) asks `VisualLayer::changes_colors`. A new colour
  effect must be added there, or a single video at the canvas size is exported
  without it (the LUT was, until the check covered it).
- A LUT file that cannot be read is skipped with an export warning, never an error;
  rules in `validation.rs` check only the path's form, never the disk. Claude's tools
  re-check stored LUT paths against the allowed folders, but let a missing one pass.
- **The desktop's editing layer lives in `crates/kadr-app-backend`** (decision
  0047): `EditRequest`, `apply_edit_request`, `OpenProject`, `ProjectView`, export
  jobs, `playback_sound`, `binary_messages`, `media_workers`. `kadr-desktop`
  re-exports them under the old paths. Anything there that
  names `kadr_tools` or Claude is `#[cfg(feature = "claude")]`, and anything that
  transcribes `#[cfg(feature = "speech")]`: the mobile app builds the crate
  without either, on Android (CI's Android job builds and lints it). A desktop
  pull request that adds an editing module adds it there, not in `src-tauri`.
- Cutting ranges out of a clip (silences, and later filler words or bad takes):
  `RemoveClipParts`, one command and one undo step, never a loop of `SplitClip` /
  `RemoveClip` / `MoveClip` (decision 0051). It only closes up the clip's own track.
- Transitions (phase 8a, decision 0050) live on clip **edges** (`entry_transition`,
  `exit_transition`), never as separate objects: no command has to update them when
  clips move. The clip touching the edge is drawn underneath by
  `kadr-engine/src/export/clip_layers.rs`; its source continues past its cut. Keep
  that file the only place deciding which clips a track shows. Code placing or
  analysing a clip's picture (blur overlay, tracking) asks it too
  (`PlannedClipLayer::placement`, `timeline_range_showing`), not the clip's keyframes
  or own range alone.
  A cut has **one** transition, the entry of the clip after it (decision 0058):
  resolve an edge with `cuts::edge_holding_transition` and change many cuts with
  `SetTransitionsAtCuts` / `RemoveTransitions` (one undo step), never a loop of
  `SetClipTransition` or an exit set at a cut.
- **Transition styles** (decision 0154): fade, slide and zoom move layers; the
  thirty others combine two whole pictures in `combine`, written twice
  (`kadr-render/src/transition_combining/combine.rs`, the reference, and
  `gpu/transitions.wgsl`): change both together. A side with no picture
  (nothing before the cut) still covers what is under it: laying it over the other
  side by its own alpha showed the arriving clip whole from the first frame of a
  reveal. A new style also goes in `transitions.ts` (both apps' list, compared by a
  test of `kadr-app-backend`), in the English and French messages and in
  `add_transition`'s description. Look at `transition_gallery -- sheet` after a
  change.
- A transition of the phone may have **borrowed** pictures: the clip before the cut
  ends earlier by `Clip::lent_to_transition`. On the phone's main track, set and
  remove transitions with `editing/cut_transitions.rs` (`setTransitionAtCut`…),
  which gives them back, never with `setEdgeTransition`, which moves nothing.
- File format changes: bump `CURRENT_FORMAT_VERSION`, add a `Migration`, keep the
  previous snapshot as a fixture in `crates/kadr-core/tests/fixtures/` (format 1:
  `vertical_interview_format_1.kadr`) with a test that it still opens. A new enum
  variant (effect kind…) needs a version bump too, even with a no-op migration: an
  older Kadr must say "newer version" rather than "damaged file".
  Sessions running in parallel (phase 8, part 2) may each change the format: each
  takes the version after `main`'s when it merges, and the one merging second
  merges `main` and renumbers its version, migration, fixture and snapshot. Two
  pull requests never ship the same version number.
- Desktop edit requests must never carry settings the user did not change: the view
  the front end draws can be behind the back end (an earlier change not answered
  yet, or Claude's change). Crop, colour, text and blur requests take `changes`
  with optional fields, applied to the project as it is then. `editor.edit`, `undo` and
  `redo` go one at a time, in order (`inOrder`): Tauri runs commands on a thread
  pool, so two requests sent together can be applied in either order. To reproduce
  such races, wrap `window.fetch` in the page and hold back `apply_edit` requests or
  answers (DevTools port).
- **Stabilisation** (decision 0053): a stabilised clip's frame is decoded at its
  camera path sample's time (`Stabilization::frame_time_for`), never at the time the
  timeline maps to, or a variable-frame-rate video shows a frame of shake. Code that
  draws or locates a stabilised clip's picture (the composer, `clip_geometry`) goes
  through `applied_stabilization_of` and `stabilization_correction_at`.
- A `SourceCorrection` makes `maps_pixels_one_to_one` false: shortcuts that copy
  pictures must keep asking it (like `VisualLayer::changes_colors` for colours).
- Never simplify or interpolate a camera path: the small motions a tolerance would
  drop are the shake itself.
- A stabilisation's `zoom_factor` is derived from its path and smoothing: change the
  smoothing with `stabilization_with_smoothing` (or build the effect with
  `CameraPathReport::stabilization_with`), never by setting the field alone.
- Stabilisation accuracy: measure changes to `camera_motion.rs` on the benchmark
  (`docs/stabilization.md`, "Benchmark"), not only on synthetic scenes. Its roll
  came from the points agreeing within a pixel (a half-pixel last fit fixed it), and
  a Gaussian high-pass counted the slow pan's curve as 0.42 px of shake (the script
  fits a local quadratic now). In Windows PowerShell 5, `>` writes UTF-16: the
  comparison script reads both, other Python scripts need `encoding="utf-16"`.
- **Speed curves and reversed clips** (phase 8q, decisions 0115 and 0116): a media
  clip's file moment is `MediaSegment::source_time_continued_at` (one speed, a
  speed curve's exact integral, mirrored when reversed). Never compute
  `source_start + speed × t`, in Rust or in the front end (`sourceTicksAt` reads
  the back end's `sourceTimeMap`); from the file back to the timeline, use
  `Clip::timeline_range_showing_source`, which swaps the ends of a reversed clip.
  A reversed clip's handles flip (before its start the file continues later), and
  its first frame is held after its end: ask `clip_geometry::last_frame_held` /
  `handle_holding_first_frame`, never the forward rule. The curve's integral uses
  big integers and its inverse a binary search: map once per frame or block,
  never per sample (the sound stretch takes a closure per output block).
- FFmpeg sound ranges: never jump exactly to a range's start. After a jump the AAC
  decoder gives nothing for the first frame and the MP3 one a damaged frame, and
  `asetpts=PTS-STARTPTS` closes the gap: the sound came up to a frame early (62 ms at
  16 kHz). `DECODING_MARGIN_BEFORE_RANGE` covers it, `sound_range_start.rs` checks it.
  A gap in a file's own sound closed up the same way: `ffmpeg/audio_segment.rs` sends
  silence through the filters in its place, over 10 ms only (never lower that limit
  without the irregular-times test).
- `TimelineSoundMixer`: a mix marks every kept sound it needs before making any
  (`SoundParts::needed_between`), and whoever makes sounds ahead asks
  `still_to_prepare` under the mixer's lock just before each one.
- Tests comparing two readings of an AAC file use a tone without noise and a small
  tolerance (0.001): FFmpeg's encoder may keep only the level of a noisy band, and the
  decoder draws that noise anew after each jump.
- The WSOLA (`kadr-media/src/sound_processing/time_stretch.rs`) centres each piece on the input
  moment the mapping gives for the middle of its place in the output. Placed by
  its start, a piece's content played `d × (1 − 1/speed)` late `d` into it: beeps
  came up to 20 ms late at 2× to 3×, on the edge of the tests' tolerance. Measure
  beep positions (not only pass or fail) when changing it.
- A reversed clip's pictures come from `ReversedFrameSource`, which reads frames
  at the file's nominal frame starts, as the analyses do: a new path that draws a
  clip's picture must go through the frame composer's `video_source_of`, or a
  reversed clip decodes a group of pictures per frame.
- **Proxies** (decision 0055): only the preview's frame composer and the thumbnail
  maker read them (`ReadyProxies`); never give proxies to the export, Claude's
  pictures or the blur analysis. Blur regions stay in the original's pixels and are
  scaled to the proxy where it is drawn. Nothing about proxies goes in `.kadr` files.
  Proxies are opaque: a video that may be transparent
  (`VideoStreamDetails::has_transparency`) gets none. swscale turns RGB into YUV
  with BT.601 whatever the tag says: RGB pictures go through
  `YuvPicture::from_rgba` (BT.709, as the export does).
- **Each platform has its own proxy format** (decision 0046): a phone gives every
  opaque video a 1280 × 720 proxy with a keyframe every 8 frames (every frame until
  decision 0074: grain at the same size), the computer
  only heavy videos a 1080p one. Take the size, rule and keyframe spacing from
  `ProxyFormat::for_this_platform()` (`ProxyCache::new` does), never from
  `LARGEST_PROXY_SIZE` or `proxy_picture_size_for`, which are the computer's, or
  a test passes on the computer and fails on the emulator. A cache only uses
  proxies whose description says they were made in its format (`madeAs`).
- Android's MP4 writer stamps the time in the files it writes: two exports of the
  same project differ byte for byte. Tests comparing exports on Android compare
  their decoded frames (`proxies.rs`, `same_exports`).
- MediaCodec times are whole microseconds, rounded down, and its reader takes a
  frame starting up to a microsecond late as started (`FRAME_START_TOLERANCE`):
  in a frame's last two microseconds a file may show the next frame. Tests that
  check the frame shown "just before the next one" stop two tolerances short, not
  one tick (`video_proxy.rs`, `times_inside_frames`).
- **Files store frame times rounded to their time unit.** Phone apps (CapCut's
  `lv_0_…` exports) count in microseconds: at 30 fps frame 2 is stored at
  66 667 µs, after its exact time, and the FFmpeg backend showed frame 1 there,
  so one exported frame in three repeated the one before (the owner saw it as
  jerky). The FFmpeg source puts a decoded frame's time back on the nominal frame
  grid when it is within one stream unit of it (`frame_time_on_grid`), rather
  than allowing a margin on requests: a margin would show the next frame in a
  clip's last tick, which the engine reads (`end − 1 tick`). Kadr's own exports
  (1/15360 at 30 fps) fall exactly on their units, so tests need a file copied
  into microseconds (`microsecond_frame_times.rs`). Check an export against its
  source frame by frame (`psnr`, `mpdecimate`), not only its frame count.
- FFmpeg's frame-threaded decoders hold back the first frame after a jump until one
  frame per thread (up to 16) has been decoded: a 1080p proxy with a keyframe every
  10 frames still took ~50 ms per jump. Proxies are written in 4 slices and read with
  slice threads (`open_video_proxy`); keep frame threads for originals (throughput).
- The preview composes a large canvas at a half (or quarter) of its size when that
  still covers the requested size (`preview::composition_size_for`). Preview tests
  that compare pixels with an export ask for at least half the canvas, or expect it.
- **Desktop preview playback asks frames ahead** (decision 0131): the preview
  thread keeps `Playback` frames in the order asked and lets a `Still` frame
  replace every frame waiting. Never send playback frames as still frames (each
  would supersede the last, and playback shows one frame per round trip, the
  jerk the owner saw), nor a seek or a pause's frame as a playback frame (it
  would wait behind the frames asked ahead). The front end draws a playback
  frame when the playhead reaches it (`playbackFrames.ts`), never when its
  answer comes. The preview thread runs its rayon loops on itself alone
  (`run_parallel_loops_on_this_thread`): on rayon's global pool, a frame took 8
  times longer while other programs kept half the cores busy (a loop over every
  core ends with its slowest piece). Measure preview speed under load too
  (a program keeping some threads busy), not only on a quiet computer.
- Python on Windows writes CRLF line endings in text mode, and Git Bash's `grep` and
  `cat -A` do not show them: patch scripts must open files with `newline=''` and
  write with `newline` set to a line feed, or the next exact-text replacement
  silently fails to match.
- Running the app while another session runs its own: port 1420 is then taken, and
  a `tauri dev` whose Vite fails still starts its window on the **other** session's
  front end. Use other ports and a separate WebView2 folder: a `--config` file
  setting `build.devUrl` to `http://localhost:1430` and `build.beforeDevCommand` to
  `npx vite --port 1430 --strictPort`, with `WEBVIEW2_USER_DATA_FOLDER` set and
  another `--remote-debugging-port`. A running `kadr.exe` cannot be deleted but can
  be renamed, which unblocks a rebuild.
- Subtitle tracks (phase 8g, decision 0056) sit in the **same stack** as video
  tracks: code that picks the tracks to draw or to show with the videos must take
  `kind != Audio`, not `kind == Video` (the frame composer and the app's
  `tracks_in_display_order` do). Cues carry no style: read it from their track.
  Read [docs/subtitles.md](docs/subtitles.md) before changing subtitles.
- Subtitles follow the timeline, but `RemoveClipParts` (and Claude's `remove_clip`
  with `close_gap`) removes the same moments from the subtitle tracks. A new command
  that removes time from the edit must do the same (`RemoveTimeFromSubtitleTracks`).
- **Sound** (phase 8k, decisions 0085 to 0087): everything that changes how a clip
  sounds (volume, fades) goes through `clip_gain` in `export/audio_mixer.rs`,
  which the export and the preview's `TimelineSoundMixer` share, and the loudness
  measure too: never in one mixer only, or the preview stops playing what the
  export writes.
- A video on an audio track is an **extracted sound**: it plays only its sound,
  shows no picture and takes no transition. Ask whether a clip shows a picture
  with its track (`validation.rs`, `clip_shows_picture(project, track, clip)`),
  never from its media's kind alone; the desktop's view and Claude's views call it
  `audio`, so `placement.ts` keeps it on audio tracks.
- Sound tests: `find_beep_starts` (kadr-media's test patterns) uses a threshold
  relative to the loudest window, so it "finds" beeps in the noise of a muted
  export. Check that something is silent by comparing a tone's absolute strength
  with an export where it plays.
- `tone_strength` (kadr-media's test patterns) measures **power** (about the
  amplitude squared): an echo at half the volume reads 0.25, not 0.5. Compare
  ratios as squares.
- **Sound effects and the pitch choice** (phase 8p, decisions 0110 and 0111): a
  clip's sound before its volume is one `ClipSoundRecipe`
  (`kadr-engine/src/clip_sound.rs`), used by the export's mixer, the preview's
  `TimelineSoundMixer` and the loudness measure. A new way of changing a clip's
  sound goes there, in plain Rust (`kadr-media/src/sound_processing/`), never in
  an FFmpeg filter or one mixer only, or Android and the preview stop sounding
  like the export. A processed sound is made whole from the clip's start (an
  echo needs the sound before it): never process a piece decoded mid-clip.
- **Beat markers** are in the clip's **source time** (decision 0112): place them
  with `Clip::beats_on_timeline` (speed, speed curves, direction, trims and
  handles included, in timeline order), never with the clip's start plus an
  offset. A beat analysis result lands only while
  `BeatAnalysisRequest::still_fits` (same clip, media and file) in the same
  opening. In onset detection, a spectral flux frame shows an onset that
  happened before its end: its time is the frame's end minus one hop, or every
  beat comes about 20 ms early.
- Python patch scripts on Windows: `open(path, "w")` writes `\r\n`, and the
  repository stores LF (`.gitattributes`). Open files with `newline=""` to keep their
  line endings, or every touched file shows as rewritten.
- `serde`'s `flatten` does not work with `deny_unknown_fields`: tool parameters that
  share a group of settings take them as a nested object (`"style": { … }`).
- **CMake** builds whisper.cpp (`whisper-rs-sys`). On the owner's computers it is
  Visual Studio's own CMake, named by the **user variable `CMAKE`** (not on the
  `PATH`). Sessions opened before it was set need
  `$env:CMAKE = [Environment]::GetEnvironmentVariable('CMAKE','User')` too. A
  `.cargo/config.toml` `[env]` value must use forward slashes or doubled
  backslashes (TOML escapes).
- `whisper-rs` 0.16: `set_abort_callback_safe` calls the closure as the generic type
  it was given but stores it boxed as `Box<dyn FnMut>`: always pass a
  `Box<dyn FnMut() -> bool>`, or the stop request reads garbage. Its progress and
  abort callbacks must be `'static`: `recognition.rs` runs whisper on a scoped
  thread and talks to it through atomics.
- Speech recognition tests need a model: `KADR_SPEECH_TEST_MODEL`, or
  `ggml-tiny-q5_1.bin` in the model folder (`%LOCALAPPDATA%\Kadr\speech-models`).
  They skip without one; CI sets `KADR_REQUIRE_SPEECH_MODEL=1` so they fail there
  instead. Never download a model without asking the owner (name, source, size).
- whisper.cpp is built with `-march=native` unless `GGML_NATIVE=OFF`: a build made
  on one processor can crash another with SIGILL ("AMX is not ready to be used!"
  just before). CI sets `GGML_NATIVE: "OFF"` and puts `GGML*` in rust-cache's key,
  because cargo does not rebuild `whisper-rs-sys` when a `GGML_*` variable changes
  (delete its build folder, or change the key). A Kadr built for other computers
  needs `GGML_NATIVE=OFF` too.
- Windows CI runners' temporary folder has a short name (`C:\Users\RUNNER~1\…`),
  which project sessions store in its long form. Tests that compare a path with
  the open project's take it from the session (`file_mode_project_file`), not from
  `tempdir()`.
- **CI jobs cancelled after 15 minutes with no step run** mean that GitHub had no macOS
  computer free, not that the code is wrong. `retry-ci.yml` starts them again (up to five
  attempts), unless another job really failed, a newer commit exists or the pull request is
  closed; its log says which. It runs as it is on `main` with a token that may start
  runs: never check out a pull request's code there. To see what it would do:
  `GITHUB_REPOSITORY=noasman971/kadr bash scripts/retry-ci-without-runner.sh --dry-run <run id>`.
- CI checksums: Windows' Git Bash has `sha256sum` but no `shasum`, and macOS 26's
  BSD `sha256sum` refuses `--check`. `ci.yml` runs `sha256sum FILE` (or
  `shasum -a 256 FILE`) and compares the hash itself.
- **FFmpeg and speech recognition are default features of `kadr-engine`** (`ffmpeg`
  and `speech`, decisions 0040 and 0043): Android builds use `--no-default-features`.
  Anything in `kadr-engine/src` that names `FfmpegBackend` must be
  `#[cfg(feature = "ffmpeg")]`, and anything that names `kadr_speech` or
  `automatic_subtitles` `#[cfg(feature = "speech")]`, or the Android CI job fails.
  Engine tests always have FFmpeg (dev-dependency), but a test file that transcribes
  needs `required-features = ["speech"]` (CI's Linux job lints the engine's tests
  without default features). Crates using the automatic subtitles depend on the
  engine with `features = ["speech"]`. On Android, `speech` is asked for by name
  (`--features kadr-engine/speech`) and needs whisper.cpp's build environment
  (next item).
- **whisper.cpp for Android** (decision 0125): `whisper-rs-sys` runs CMake through
  the `cmake` crate, which reads `CMAKE_TOOLCHAIN_FILE_<target>` and
  `CMAKE_GENERATOR_<target>` (`aarch64_linux_android`…). They name
  `crates/kadr-speech/android/whisper.toolchain.cmake` (the ABI, Android 9, the
  shared C++ runtime, the processor features, MSVC's `/utf-8` removed, then the
  NDK's own file) and Ninja; `scripts/android-speech-build-environment.ps1` sets
  them, and puts the Android SDK's CMake (which has `ninja.exe`) on the `Path` on
  Windows. Without them the build fails in CMake with Visual Studio errors.
  Cargo does not watch the toolchain file: after changing it, `cargo clean -p
  whisper-rs-sys --target <triple>` (CI's cache key hashes it). On a Windows
  computer `whisper-rs-sys` also asks to link `advapi32`, for Android too:
  `kadr-speech`'s `build.rs` puts an empty library of that name on the link path.
  Programs that recognise speech on Android need the NDK's `libc++_shared.so`
  beside them (`LD_LIBRARY_PATH` in `adb shell`, `jniLibs` in an APK). Phones get
  whisper.cpp for ARMv8.2 with the dot product and fp16: `SpeechRecognizer::load`
  refuses an older processor (`ProcessorTooOld`) rather than crash on an unknown
  instruction.
- **MP3 on Android** (decision 0126): the MediaCodec backend writes MP3 with LAME
  (`mp3lame-encoder`, kadr-media's `lame` feature, turned on by `mediacodec`); the
  FFmpeg backend still uses FFmpeg's `libmp3lame`. Change one only with the other
  in mind: their files should stay alike (256 kbit/s, joint stereo, Info tag).
  Android **reads** MP3 oddly: its extractor's duration counts the LAME tag's
  delay and padding, the framework holds the padding back so the times on the
  decoder's buffers run ahead of their sound (unevenly at first), and after a
  jump the extractor reports the time asked for, not the frame's. MP3 sound is
  timed by counting samples from the first frame given (`audio_segment.rs`), so
  never jump in an MP3: `pass_mp3_frames_before` passes over the compressed frames
  before the range (decision 0126). Check MP3 timing against FFmpeg on the
  computer, never against the phone's own reading.
- Rustdoc links to an item that exists only with a feature (`crate::FfmpegBackend`)
  break `cargo doc --no-default-features`: name it in backticks instead.
- `kadr-media` code that the engine uses outside the backends (`picture_shrinking`)
  must not depend on a backend feature. CI's Linux job runs `cargo doc -p
  kadr-engine -p kadr-media --no-deps --no-default-features`, which builds
  `kadr-media` with neither `ffmpeg` nor `mediacodec` (doc has no
  dev-dependencies). The engine's tests and clippy get FFmpeg through their
  dev-dependency and hide it. Run that command before pushing such a change.
- Android toolchain: SDK in `%LOCALAPPDATA%\Android\Sdk`, with NDK r30
  (`ndk\30.0.16248370`) on the laptop and 27.1 (`ndk\27.1.12297006`, from Android
  Studio) on the desktop PC; Git Bash sessions need `ANDROID_NDK_HOME` exported.
  Since command-line tools 23, `sdkmanager` is a deprecated wrapper whose installs fail
  ("Failed to connect to remote repository"): use
  `cmdline-tools\latest\bin\android.exe sdk install ndk/<version>`. PowerShell's
  `Expand-Archive` unpacked 100 files of a 150 MB zip in 30 minutes: use `unzip` from
  Git Bash.
- **Device tests** (`scripts/run-android-tests.ps1`, docs/android.md): start your
  own emulator headless on its own port (`-port 5560`) and stop only that one
  (`adb -s emulator-5560 emu kill`); another session's emulator may be running
  (`emulator-5554`). Start it with `-feature -Vulkan`: the emulator's Vulkan
  crashed the emulator itself during `kadr-render`'s GPU tests, in the default and
  `swiftshader_indirect` modes. Its OpenGL ES 3.0 has no compute shaders, so the GPU
  renderer refuses it and the GPU tests skip; allowing it there (WebGL 2 limits)
  drew wrong pictures, see docs/android.md before trying again. The script needs
  FFmpeg set up for the desktop build (it writes a desktop-made video for
  `kadr-media`) and stops without it; `-WithoutDesktopMadeVideo` skips that check.
- `cargo ndk` swallows cargo's JSON messages (no test program paths): the script
  asks cargo again inside `cargo ndk-env --json`'s environment. `powershell -File`
  passes `-Packages a,b` as one string: the script splits on commas and spaces.
- `insta` snapshots live in the source folder, absent on the device: snapshot
  assertions are `#[cfg(not(target_os = "android"))]`.
- MediaCodec (decision 0042, "Lessons"): Codec 2 names a flexible-YUV encoder's
  input layout in `android._color-format`, not `image-data`; Android's AAC encoder
  hides a 2048-sample delay, so the sink stamps AAC frames itself
  (`aac_timing.rs`) and the priming gets negative times (an edit list), on
  Android 11 (API 30) and later only: Android 9 and 10's MP4 writer aborts the
  whole app on a negative time (`CHECK_GE`, no error returned), so the priming is
  left out there. Never give `Mp4Muxer` a negative time without asking
  `takes_times_before_zero()`. Extractor
  times can be negative: tell the end of a track with `getSampleTrackIndex`, never
  with a negative time. Android's MP4 writer counts the priming in the track
  duration. Measure frame rates from one-frame gaps (B-frames). Exported sound with
  negative times is checked on API 36 only. A new AAC decoder drops the track's
  `encoder-delay` wherever it starts (128 ms at 16 kHz): start reading that much
  before the margin (`decoding_start_in_microseconds`).
- fontdb loads no system fonts on Android: `TextRasterizer` reads `/system/fonts`.
- **Engine tests run on Android too** (decision 0045): they take their backend from
  `crates/kadr-engine/tests/support/mod.rs` (`mod support;`,
  `test_media_backend()`; unit tests: `crate::test_media`), FFmpeg on the computer
  and MediaCodec on Android. Never name `FfmpegBackend` in a new engine test; a
  test needing what only FFmpeg does (proxies) is
  `#[cfg(not(target_os = "android"))]`, or the device run fails. Engine examples
  use `create_platform_media_backend()`, or `required-features = ["ffmpeg"]`.
  What differs between backends goes through the helper too: a report's encoder
  is `libx264` on the computer, `c2.android.avc.encoder` on Android
  (`is_software_h264_encoder`). To look at what a phone exported, run the script
  with `-KeepExportsIn <folder>` (tests call `keep_export_for_inspection`).
- MediaCodec: **never `flush` a decoder before its first output** (a picture or a
  format change): it forgets its SPS and PPS and gives flexible YUV with no layout
  ("colour format 0x7f420888"). The first frame a preview or blur asks for is rarely
  the first one: kadr-media's round trip only read from the start and missed it.
- MediaCodec exports leave out the sound's partial last AAC frame when it would
  end after the pictures (`final_samples_to_encode`): Android's MP4 writer cannot
  mark the padding, and files lasted up to 21 ms longer than their pictures.
- Windows PowerShell 5.1: running `run-android-tests.ps1` with `*>` (or `2>&1`)
  turns cargo's progress on stderr into an error that stops the script
  (`$ErrorActionPreference = 'Stop'`). Run it without redirection, or as
  `powershell -File …` from Git Bash with the redirection outside.
- **Tauri Android app** (`apps/mobile`, docs/android.md "Tauri app (trial)"):
  Tauri's CLI puts the Rust library into `gen/android/app/src/main/jniLibs` with a
  **symbolic link**, which Windows refuses without Developer Mode (the owner's
  computers): `tauri android build` stops after the 10-minute Rust build with
  "Creation symbolic link is not allowed". `scripts/run-android-trial.ps1` then
  copies the library itself, writes `assets/tauri.conf.json` (what the CLI's
  `inject_resources` writes) and runs Gradle without the task that would link it
  again (`assembleUniversalRelease -PtargetList=… -PabiList=… -ParchList=… -x
  rustBuildUniversalRelease`). Never turn Developer Mode on without the owner.
- `cmd` started by Claude's tools does not look for programs in the current folder
  (`NoDefaultCurrentDirectoryInExePath=1`): run `.\gradlew.bat`, not `gradlew.bat`.
- Windows PowerShell 5 scripts: everything a native program prints inside a
  function becomes part of the function's return value (`$apk` became Gradle's
  whole log plus the path, and `adb install` "succeeded" on `BUILD SUCCESSFUL`):
  pipe such calls to `Out-Host`. `& program 2>&1` under `$ErrorActionPreference =
  'Stop'` turns the program's first error-output line into a fatal error (adb
  writes progress there): lower the preference inside the function. A variable
  followed by a colon in a string (`"$outputs:"`) is a parse error: `${outputs}:`.
  Check a script with `[System.Management.Automation.Language.Parser]::ParseFile`.
- `gen/android` is in the repository (the root `.gitignore` leaves out only
  `gen/schemas`); its own `.gitignore` files leave out `build`, `local.properties`,
  keystores, the copied `jniLibs/**/*.so`, the generated `java/.../generated` and
  `assets/tauri.conf.json`. The first Gradle build downloads Gradle, the Android
  Gradle plugin and AndroidX, and installs SDK platform 37 (`compileSdk`) by itself.
  `JAVA_HOME` is Android Studio's `jbr` folder.
- The trial APK is a release build: not debuggable, so `adb shell run-as` cannot
  reach the app's private folder. Its files live in its external folder,
  `/sdcard/Android/data/org.kadr.mobile/files/Movies` (Tauri's `video_dir()`),
  which `adb push`, `ls` and `cat` reach. wry copies the web console to logcat only
  in debug builds: `kadr-mobile` logs through `__android_log_write` (tag `Kadr`),
  and the `web-inspector` feature (`tauri/devtools`) opens the web view to Chrome
  DevTools: `adb forward tcp:9333 localabstract:webview_devtools_remote_<pid>`.
  DevTools' `Input.dispatchTouchEvent` gives the page real touch pointer events.
- On a fresh emulator, start the mobile app once before pushing a video into
  its `Media` folder: a folder made by `adb shell mkdir` belongs to `shell`, and
  the app cannot read what is in it ("not a video, a picture or a sound Kadr can
  read"). Delete such a folder, start the app (it makes its folders), then push.
- The mobile front end imports the desktop's code as `$desktop/...` (tsconfig
  `paths`, Vite `resolve.tsconfigPaths`), with `tsconfig: "./tsconfig.json"` in
  `vite.config.ts`, or Vite reads the desktop's tsconfig and fails without the
  desktop's packages. Import only `.ts` and `.css` files from the desktop, and keep
  those free of package imports: a desktop `.svelte` file made svelte-check load the
  desktop's `svelte.config.js`. A new `npm install` crashed npm 10.9 ("reading
  'edgesOut'"): the mobile lock file was started from the desktop's.
- Git Bash rewrites arguments that start with `/` (`adb shell screencap -p
  /sdcard/x.png` got a Windows path): run such adb commands from PowerShell, or set
  `MSYS_NO_PATHCONV=1`. Screenshots: `screencap` to the device, then `adb pull`
  (a redirected `exec-out` in PowerShell 5 writes UTF-16 and breaks the PNG).
  With `MSYS_NO_PATHCONV=1`, `adb push` no longer finds a computer file named
  `/c/Users/…` either: give it as `C:/Users/…`.
- A file pushed into the emulator's shared storage (`/sdcard/Download`,
  `/sdcard/Music`) is for Android's pickers once MediaStore knows it: index it
  with `adb shell content call --uri content://media --method scan_volume --arg
  external_primary`, and check with `content query --uri
  content://media/external/downloads` (or `audio/media`).
- The headless emulator (`-no-window`) runs the web view, WebGL and
  `requestAnimationFrame` normally: the trial measures there without a screen.
- `MainActivity` handles `uiMode` changes itself (Tauri's manifest), so switching
  the system to dark does not recreate it: it asks for its bars again in
  `onConfigurationChanged`. The mobile app is always dark (decision 0145), so
  both bars are `SystemBarStyle.dark`, never plain `enableEdgeToEdge()`, which
  follows the system and draws dark icons on black.
- **The mobile look** (decisions 0145 and 0147): a component uses the tokens, white
  (`--color-chosen`) for a chosen state; the accent, for a main action, is white too,
  and only the timeline's lanes have colours. A sheet that acts on the preview reports
  its height (`BottomSheet`, `sheetSpace`) and the preview shrinks above it; one that
  does not takes `dims`, and one with grids of tiles `grows`. To see a front-end
  change in the installed APK without the 25-minute build, run the new `vite build`'s
  code in the page through DevTools (Android's web view answers its own files before
  DevTools' `Fetch` sees them); its screen captures leave the canvases out, `adb shell
  screencap` does not.
- **An edge a finger moves on the phone's timeline** goes through `pullEdges`
  (`EditorTimeline.svelte`, decision 0148), which lands it exactly on a moment
  (`isExact`: never rounded to a frame, a clip may end between two), or it neither holds
  nor clicks.
- **A view's lightest vibrations are not felt on some phones** (`performHapticFeedback`:
  `SEGMENT_TICK` is played, too softly): `HapticFeedback.kt` plays the vibrator's
  predefined clicks. `adb shell dumpsys vibrator_manager` says what was really played.
- **Edits tried out under a finger** (decision 0147): `editorSession.tryOut` (and a
  `Slider` with `showsLive`) catches only an edit that reaches `editorSession.edit`
  before the tool's first `await`. One sent through `sendChange` or a command of its
  own (a look, a title's built-in style) would be made for real at every movement.
- **Edits counted from what a clip shows** (a quarter turn, a mirror, a speed curve)
  go through `editorSession.editInTurn`, which makes the request once the edits
  before it are answered: built at the tap, two quick taps count as one. It cannot
  be tried out. Choosing or copying a file goes through `whilePicking`, before the
  edit is sent, never inside `sendChange`: the queue would wait for the picker.
- **Chromium's range input takes the value under the finger at pointer down**, so
  scrolling a sheet changed what the finger landed on. A new slider on the phone goes
  through `SliderGesture` (`gestures/sliderGesture.ts`) and, when it sends edits,
  `SliderValue` (`Slider.svelte` uses both, `StepSlider.svelte` the gesture alone).
- In a sheet of tiles, look for the chosen one with `.grid [aria-checked=true]`: the
  settings under the tiles have checked radios of their own.
- **The phone's back button** (`apps/mobile`, `state/backSteps.ts`) leaves the
  highest step, by level (project, selection, full screen, panel, sheet), not the
  last added: a panel or screen that is not a `BottomSheet` calls `addBackStep` with
  its level when it mounts, or the button leaves what is under it.
- **A phone's web view may be old.** Android's gives a page the bars'
  heights (`env(safe-area-inset-*)`) only since version 136, and shrinks the visual
  viewport for the keyboard only since 139 (the API 36 emulator has 133). A
  full-screen page uses `--safe-top` and `--safe-bottom` (`mobile.css`), which also
  take what `ScreenEdges.kt` says, never `env()` alone.
- **`MainActivity`'s `configChanges`** (`AndroidManifest.xml`) lists what Android may
  change without making the activity again (letters, display size, language…). A
  change left out restarts the page, and what it held in memory is lost; the back end
  goes on, and `start_page` gives the new page the open project and the export.
- **An object given to the page** (`addJavascriptInterface`) needs
  `@JavascriptInterface` on its methods and to be in `org.kadr.mobile`:
  `proguard-rules.pro` keeps those only, and a release build drops the others, which
  only the page calls.
- **A new long task on the phone** goes in `needsScreenOn`
  (`state/screenOn.svelte.ts`), or the screen turns off in the middle of it and stops
  the page's animation frames.
- **The emulator reads no HEVC in 10 bits**: `c2.goldfish.hevc.decoder` and
  `c2.android.hevc.decoder` both refuse. Test HDR there with VP9 profile 2, and HEVC
  on a phone, where `adb logcat -s Kadr` says how each video was read (docs/android.md,
  "Colours, and the log line of each video").
- **A phone's preview reads originals small** (decision 0073):
  `open_video_source_for_preview`, for the preview and thumbnails only, never the export
  or an analysis. A picture shown may then be smaller than its media's description: ask
  the picture its size. Take a codec buffer's memory through `codec_memory`: a codec
  Android took back makes the `ndk` crate panic. A new user of videos on the phone closes
  them when idle: three 4K decoders left open were enough to lose one.
- **A phone's GPU reads large videos** (decision 0074,
  `kadr-media/src/mediacodec/gpu_reading/`) whenever pictures are asked smaller than the
  video. The emulator's GPU cannot (no `GL_EXT_YUV_target`): it only tests the way back to
  the processor, so check such a change on a real phone. `KADR_GPU_READING=off` compares
  both ways. A shader's maths follow `dynamic_range`: change both together.
- **A program started from `adb shell` has no binder threads**, and a recent phone's codecs
  then never answer ("stopped responding"): whatever starts a codec calls
  `receive_system_messages()` first.
- **Android's own H.264 encoder lies about flexible YUV** on Android 17 (planar said,
  semi-planar read): take an encoder's colour format from `input_color_format_for`. A test
  video written by the software encoder with wrong colours looks like a decoder's bug.
- **Ninja and CMake on the laptop** come from Visual Studio's build tools
  (`…\2022\BuildTools\Common7\IDE\CommonExtensions\Microsoft\CMake`, in `Ninja` and
  `CMake\bin`), not from the Android SDK: put both on the `Path` for whisper.cpp.
- **The phone's proxies are a queue** (decision 0146): another project calls
  `make_only_proxies_of`, files added to the open one `make_proxies_of_too`. Never
  stop the proxy being made for a newer video: of twenty, only the last was made.
- On Android a thumbnail read from an original is the keyframe before its moment
  (`VideoFrameSource::quick_frame_near`), up to a second early: a test that checks a
  thumbnail's exact picture there needs the video's proxy.
- **Measuring on the emulator** (docs/android.md, "Measurements"): its H.264
  decoder is `c2.goldfish.h264.decoder`, which decodes on the PC with FFmpeg, and
  with `-gpu swiftshader_indirect` the web view's WebGL runs on the PC's processor
  (SwiftShader). Engine, drawing and start times there say nothing about a phone,
  and neither does the cost of copying bytes through the web view: the owner's
  phone moved them three times faster than the emulator's best sitting.
  Its numbers also move with the PC's load and are worse right after it boots (a
  second sitting on a busier PC was slower in every step, engine included):
  compare variants within one sitting, after a first run to warm it up, and
  interleave them (it drifts within a sitting too). Even the bytes' cost moves:
  a frame's transfer cost 15 ms per MB on 2026-12-04 and 5 on 2026-12-10, with
  only one emulator running. There the engine is the limit at every pipeline
  depth, so the emulator cannot tell how many frames ahead a phone needs.
- **Phones over USB** (docs/android.md, "Building and running it"): Samsung's
  Auto Blocker refuses USB debugging, and Windows then sees only a media device;
  the owner turns it off, never Claude. The owner's phone dropped its USB link
  several times in one run, and a drop fails every measurement left in that call
  of `run-android-trial.ps1`: measure one at a time (`-SkipInstall -Video …
  -FramesAhead n -Runs 1`), each once `adb devices` lists the phone. The phone's
  name in Windows holds the owner's first name: never quote it in docs or pull
  requests.
- **Never uninstall Kadr from the owner's phone**: its projects go with it. Each computer
  makes its own `~/.android/debug.keystore`, and Android refuses an update signed with
  another key: `run-android-trial.ps1` then stops (before 2026-12-23 it uninstalled the
  app). Sign the APK again with the phone's key instead.
- The trial app takes `measure-request.json` when it starts, and deletes it: stop
  the app before leaving one (`run-android-trial.ps1` does), or an app still
  starting takes it, gets stopped, and the script waits its whole timeout.
- Renderer settings that should help on a real GPU (`preserveDrawingBuffer:
  false`, `texSubImage2D` into the same textures) made the upload and draw slower
  on SwiftShader: measure such changes before keeping them, on the device that
  decides.
- WebGL calls return before the GPU has worked, and Chromium's `gl.finish` is only
  a flush: time an upload and draw with a fence (`apps/mobile/src/lib/preview/gpuCompletion.ts`).
- Tauri on Android: an `invoke` answer of 1 KB or more comes back in two steps (an
  `eval`, then a fetch through `shouldInterceptRequest`). A URI scheme protocol
  (`register_asynchronous_uri_scheme_protocol`) is one fetch, served at
  `http://<scheme>.localhost/` on Android and Windows, another origin than the
  page's (`http://tauri.localhost`): its answers need `Access-Control-Allow-Origin`
  and the CSP's `connect-src` must name the scheme. Release builds forbid
  cleartext traffic (`usesCleartextTraffic=false`), so a localhost HTTP server is
  no way around it.
- **Title styling** (phase 8l, decision 0090): outline, shadow, glow and box are
  drawn on the CPU into the text's picture (`kadr-render/src/text_effects.rs`), never
  in the shaders, so both renderers agree by construction. A new effect needs a
  field in `TextStyle` (and `SubtitleStyle` if subtitles share it), a format bump and
  migration, its limits in `validation.rs` (`find_title_style_problem`), a
  `TextStyleChanges` entry and a layer in `text_effects.rs`. The picture grows by the
  effects' reach equally on both sides: keep it so, or adding a shadow moves the
  title.
- `cosmic-text`'s `with_pixels` gives mask glyphs the colour **without its alpha**:
  a 50 % white title was drawn opaque. Draw glyphs through
  `TextRasterizer::draw_glyph`, which applies it.
- `cosmic-text` asked for a **weight a family lacks** (Anton in bold, Poppins in
  regular) silently draws another family. `TextRasterizer` first picks a weight the
  family has (`font_library.rs`, `ChosenFace`): never pass a style's weight straight to
  `Attrs`. Bundled families are drawn from Kadr's files only; adding one is described
  in `crates/kadr-render/README.md`.
- **Title animations** (decision record 0155): a style is a variant and its id in
  `kadr-core`'s `text_animation.rs` (`ALL`), its motion in `kadr-render`'s
  `text_motion.rs`, a choice in `kadr-app-backend`'s `editing/text_animations.rs` and
  its words in both languages. What moves the whole picture is a `LayerMotion`, never a
  pose: a pose draws the letters again on every frame. After a change, look at the
  sheets of `kadr-engine`'s example `text_contact_sheets`.
- `cosmic-text`'s letter spacing is also added after each line's last letter: the
  measured width and the underline leave it out, or alignment shifts.
- Saved title looks (decision 0091) live in `title-style-presets.json` in the app's
  configuration folder; `kadr-mcp` finds it next to its `--kadr-settings` file. A
  `KadrToolbox` has no presets file unless the host sets one
  (`set_title_style_presets_file`): tests give one in a temporary folder, never the
  user's.
- **Export formats** (phase 8n, decisions 0100–0102): every export goes through
  `kadr_engine::export_file` with a `FileExport`, and interfaces call
  `check_file_export` before starting one, so bad settings and missing encoders
  are refused at once, not in the background task. What a backend writes comes
  from `MediaBackend::export_capabilities()`, measured **once per program** by
  starting each encoder (a `OnceLock`): tests that need HEVC or MP3 ask it and
  accept the unavailable answer (CI has no NVENC; an FFmpeg build may lack
  libx265 or libmp3lame), and a graphics driver changed while Kadr runs is seen
  only after a restart.
- HEVC in MP4 must be tagged `hvc1` (FFmpeg writes `hev1`, which Apple's players
  refuse): `ffmpeg/stream_tag.rs` sets it; Android's MP4 writer writes `hvc1`
  itself. libx265 writes its settings on the error output unless
  `x265-params=log-level=error`, and is slow (137 s for 10 s of 1080p at
  `superfast` on the desktop PC): never a slower preset, hardware HEVC first.
- The `gif` crate's encoder writes the file's end in `Drop` and panics when that
  fails (a full disk, a cancelled export) unless the `raii_no_panic` feature is
  on: keep it.
- `cargo ndk` passes its own `--message-format`: adding one fails with "cannot
  specify two kinds of `message-format` arguments".
- The device test script copies every test program first: on a `-read-only`
  emulator, `kadr-engine`'s debug programs alone no longer fit ("No space left on
  device", the ones not copied reported as failed). Run one `-Packages` at a time
  and push the rest one by one (docs/android.md).
- **Freeze frames** (phase 8m, decision 0097) are a fourth `ClipContent`
  variant, `FrozenFrame`: one moment of a video held for a duration, no sound.
  Code that needs a clip's file asks `Clip::media_asset_id` (media clips and
  freeze frames), never `MediaSegment` alone, or a freeze frame loses its blur
  overlay, frame rate or thumbnails. Its source time never follows the timeline
  (`source_time_continued_at`): draw it through the same path as a video. Blur and
  stabilisation analyses are refused on it (two pieces of a cut freeze share one
  footage).
- **Mirroring** (decision 0098) is two booleans in `ClipTransform`, applied by
  `LayerPlacement`'s `PictureFlip` to the cropped window before scale and rotation.
  Crops and blur regions stay in source pixels; the app's blur overlay inverts the
  whole source-to-canvas matrix, so it follows. A mirrored layer is never
  `maps_pixels_one_to_one`.
- **A touch's click lands on what its lift opened.** A sheet opened on
  `pointerup` is under the finger when the click that follows comes, and the
  click pressed a button there (the mobile clip menu's *Replace* opened the
  photo picker on the emulator) or its backdrop, which closes it. A gesture
  that ends with a tap and opens something calls
  `swallowClickAfterLift(window, …)` (`apps/mobile/src/lib/gestures/ghostClick.ts`).
- Node's `EventTarget.removeEventListener(type, listener, true)` ignores the
  boolean: a listener added with capture stays. Pass `{ capture: true }` to
  both calls, or a test under vitest sees the listener run forever.
- A Svelte menu or dialog whose parent clears the state its props read when it
  closes (`clipMenu = null`) must not read those props in an action run as it
  closes: `ClipMenu` and `ReplaceMediaDialog` keep the clip they opened on
  (`untrack(() => clip)`), and run the action before calling `onClose`. The bug
  showed only in the running app ("Cannot read properties of null").
- **Mobile editor** (`apps/mobile`, decision 0047): code under
  `#[cfg(target_os = "android")]` (the photo picker's plugin) is compiled by
  neither the computer's build nor its clippy, and a missing `use` failed the APK
  build ten minutes in. Lint it first with `cargo ndk --target x86_64 --platform
  28 clippy -p kadr-app-backend -p kadr-mobile --no-default-features --features
  kadr-engine/mediacodec,kadr-engine/speech --lib -- -D warnings` (CI's Android
  job does too), after `. .\scripts\android-speech-build-environment.ps1` and
  `Set-AndroidSpeechBuildEnvironment`: `kadr-mobile` always builds whisper.cpp
  (decision 0125). An APK whose library needs `libc++_shared.so` and does not
  carry it is refused when the app starts: `run-android-trial.ps1` copies it.
- The frame protocol (`kadr-frame`) answers with `Cache-Control: no-store` and the
  front end fetches with `cache: "no-store"`: after an edit, the same address
  shows another picture, and the web view kept the old one.
- The mobile playhead stands on frame starts (`lastFrameStartOf`): one tick
  before the end, MediaCodec's microsecond rounding showed the frame after the
  cut.
- **The mobile keyframe under the playhead is the closest one less than a frame
  away** (decision 0144), never the one at the same tick: the playhead stands on
  frame starts, and a clip can start between two (after a speed change).
  `editorSession.edit` moves values changed at the playhead onto it
  (`movedOntoKeyframe`): send a value change through `edit` with `timeTicks`,
  never straight to `applyEdit`, or it adds a second keyframe beside the first.
- Android's photo picker hides the chosen file's name (`OpenableColumns` gives
  its gallery number, `34.mp4`): `MediaPickerPlugin.kt` names such a copy like
  a camera video. Its Kotlin is compiled only by Gradle (the APK build).
- A photo rewritten with `adb` (`screencap -p /sdcard/a.png`, `cat > …`) while
  Android's photo picker is open reaches Kadr cut at its old length: "This picture
  could not be shown", and an export that fails naming the file. The picker itself
  serves it so: reading past the size it announces changes nothing. Give each test
  picture its own name and index it before opening the picker.
- **Mobile playback's sound** (decision 0049): the back end mixes it with the
  shared `kadr-app-backend::playback_sound` (the desktop's
  `TimelineSoundMixer`), and the frame player shows each frame when its sound
  is heard (`soundPlayer.ts`, `heardAt`, from `AudioContext.getOutputTimestamp`).
  Never time frames by `performance.now()` alone while sound plays. A new
  context's clock stands still, then jumps (0.5 to 0.7 s on the emulator) after
  `resume()`: schedule the first piece only once `currentTime` moves.
- An emulator started with `-no-audio` has no sound device, and its Web Audio
  clock crawls (0.18 s per second): playback that follows it runs in slow
  motion. Start it with sound to check playback, and turn its media volume
  down with `KEYCODE_VOLUME_DOWN` key events (`cmd media_session volume --set 0`
  did not stick).
- **Mobile exports go to the gallery** (decision 0049): from Android 10 on,
  `GalleryPlugin.kt` moves a finished export into `MediaStore`
  (`Movies/Kadr`) and deletes the app's copy, so the `Exports` folder is
  empty after an export. Look for it with `adb shell content query --uri
  content://media/external/video/media --projection _display_name:relative_path`
  or in `/sdcard/Movies/Kadr`. `share_export` shares only `content://media/`
  addresses and plain names of the `Exports` folder, never a path the page
  sends. On Android 9 the plugin first asks for the storage permission
  (decision 0144); no emulator here runs that version, so that path is only
  compiled.
- The mobile timeline's thumbnails are asked by media number with the view's
  `openingIdentity` (`get_thumbnail` refuses another opening's), and the
  front end's cache (`thumbnailCache.ts`) forgets everything, answers still to
  come included, when the opening changes: every mobile project's media
  numbers start at 1, so an answer for the old project would show another
  video's frames.
- **Mobile back end:** never call `Editor::replace` from a command. Opening, creating
  and closing go through `MobileState::replace_project`, which frees what the project
  left held, and an export's start through `make_room_for_an_export`. Take what a
  request needs (snapshot, sound, waveform ticket) inside `with_open_project`, or a
  late call reaches the next project.
- Svelte 5's `$state` wraps plain objects in proxies: after `this.state = {
  video }`, `this.state.video === video` is false. Compare an id or a path
  (the mobile export's move into the gallery compares its file path).
- A Svelte `$effect` does not run again when a `$state` gets the value it
  already has: the mobile notice's timer followed the words, and a second
  "Undone: change the speed" faded with the first one's timer. Follow a
  counter (`noticesShown`) when the same value means a new event.
- A phone edit that changes a main-track clip's length (its speed, its speed
  curve) must keep the main track magnetic: run it through
  `later_clips::execute_with_later_clips_following` (`kadr-app-backend`), which
  inserts time before the clip grows (a transaction validates after each
  command) or removes the empty stretch after it shrinks
  (`RemoveTimeFromTrack`), in the same undo step (decision 0142).
- Comparing an export with its source with FFmpeg's `psnr`: FFmpeg 7.1 and later
  convert between the inputs' colour spaces first, and an untagged HD source is
  read as BT.601 there but as BT.709 by Kadr (`YuvMatrix::assumed_for_size`).
  The cut looked off by 18 dB (22 instead of 41) until the source was tagged
  like Kadr reads it: `[1:v]setparams=colorspace=bt709:color_primaries=bt709:color_trc=bt709:range=tv,...`.
  Compare YUV values, not PNGs, for the same reason.
- Emulators can vanish mid-session (both did on 2026-12-04, with nothing in
  Windows' logs): when adb says the device is not found, look for `qemu`
  processes, and restart only your own emulator on its own port.
- **The project is written just after the answer to an edit** (decision 0076). Whoever
  reads its file, tests included, first waits for `OpenProject::saving().finish()`,
  without holding the project. The apps write project files with
  `project_writer::write_project_file`, never `save_project_file` directly.
- **Whoever closes or replaces the open project calls `OpenProject::save_before_leaving`
  while holding its slot**, and refuses when it fails. Never `take()` it out first: an
  app that exits meanwhile finds nothing to wait for, and the last edit is lost.
- On Android, going to the background does not wait for the app: tao posts `onPause` to
  another thread and returns. `WindowEvent::Suspended` can start work, never hold the
  system back.
- The desktop's view is replaced, never changed in place (`$state.raw`): a value changed
  inside it draws nothing. Unchanged clips keep their objects from one view to the next
  (`viewReuse.ts`), and only the clips on screen are in the page (`drawnClips.ts`): a
  script looking for a clip's element scrolls to it first.
- A view never asks the disk (`KnownFiles`), or a sleeping disk freezes every edit. Find
  the clips touching another with `Track::clip_touching_start_of` / `clip_touching_end_of`,
  never by a search per clip; `project_view_reference.rs` compares the view with the slow,
  simple one.
- The scratchpad is shared by every agent of a session: work in a folder of your own
  there, and never clean it with a wildcard.
- **Overlays on the phone** (decision 0157) are ordinary clips on a video track above the
  main one. A track above it that holds a video, a photo or a freeze frame is an overlay
  lane, any other a title lane (`isOverlayTrack`, `titleLanes.ts`). A tool that finds a
  clip by lane asks `overlayOf` too, and `acceptView` must know it, or the selection is
  lost at the next edit.
- Put clips on overlay tracks with `editing/overlays.rs` only: it keeps them under the
  titles, removes a track left empty, and never lets a tool put one past the end of the
  main video (`brought_within`, `lay_over`), or the project goes on over black. An
  overlay has its own requests for speed, speed curve, copy and reset
  (`setOverlaySpeed`…): the main clips' ones are refused when the next overlay is in the
  way, or bring it to full size, hiding the video. An edit that moves the subtitles is
  not for an overlay.
- The phone's page can be looked at without a phone: Vite with a script that answers
  `window.__TAURI_INTERNALS__.invoke` and the `kadr-frame` address, in a headless Edge
  driven through DevTools with touch events (360 px wide).
- **Sounds found on the internet** (decision 0156): only `kadr-sounds/src/web.rs` opens a
  connection, to a short list of hosts, following redirects by hand. A new source is one
  file behind `SoundSource`, with a trimmed saved answer in `tests/answers/`; tests never
  reach the sites. The page only names a sound by its id: never let a command take an
  address. A French word that finds no sound goes in `kadr-sounds/src/vocabulary.rs`, in
  the singular and without accents.
- **A YouTube link** (decision 0161) goes through `VideoLink`, which keeps the video's name
  alone: never hand what was pasted to yt-dlp. A new option of its command line goes in
  `kadr-sounds/src/video_reading.rs`, with `--ignore-config` and `--no-plugin-dirs` kept.
  yt-dlp's Windows program starts a second copy of itself: stop it through
  `RunningProgram`, which ends the whole tree. Its errors are recognised by their words
  (`meaning_of`), which change with its versions. Tests use the stand-in program of
  `kadr-sounds/tests/support/video_program.rs`, never YouTube.
- **On the phone, a YouTube link** (decision 0162) is read by NewPipeExtractor, in
  `VideoPagePlugin.kt`; its state is the desktop's (`$desktop/sounds/videoSounds.ts`, free of
  packages and Svelte). Its files come from jitpack.io, which could give others under the
  same name: `gradle/verification-metadata.xml` holds their SHA-256, and a new version
  changes both (docs/android.md, "The link of a YouTube video"). R8 can break it without a
  word at build time: only a real link in a release APK tells.
- **YouTube refuses the sound of about one visit in three** (403 on the address it has just
  given, measured on 2026-12-28 with NewPipeExtractor and with yt-dlp): each visit is drawn
  anew, so read the page again (`MOST_READINGS_FOR_A_SOUND`, `MOST_QUICK_RUNS`) before
  suspecting Android, R8 or the address. Measure such a fault over ten visits, never one.
- **An APK that stops as it starts** with "no non-static method … getPluginManager" was built
  without `gen/android/app/proguard-tauri.pro`. Tauri's build script writes that file, and
  does not run again when a build folder is shared with another checkout:
  `run-android-trial.ps1` then stops and says what to run.
- **Tauri's Kotlin `Logger` writes nothing in a release build**, the only one made here: a
  plugin that must leave a trace calls `android.util.Log` with the tag `Kadr`.
- `*.googlevideo.com` sends more than about 10 MB asked at once at the pace of listening
  (31 kB per second instead of 6 MB): ask for pieces (`video_pages.rs`), and measure with a
  video of a quarter of an hour, since a short one shows nothing. Its addresses are tied to
  the connection they were given to.
- **Rust 1.101 and later refuse to start a `.cmd` or `.bat` file** when an argument holds
  `"`, `%` or `^`: a test's stand-in for a program is compiled with `rustc`, not a script.
- An addition of a sound is a `SoundLanding` (`sound_search.rs`): a new way of bringing a
  sound into the project starts one, or closing the project would not stop it.
- A found sound is an ordinary media with `<file>.credit.json` beside it, nothing in the
  `.kadr` file: code that copies or moves a project's media must take that file too, or
  the credits are no longer listed.
- `SoundSearch::start_adding` is called with the project held (`with_open_project`), and
  whatever replaces the project then calls `stop_all_additions`.
- **Two Tauri commands sent one after the other may run in the other order**: a "stop"
  followed at once by a new request can end the new one, which then answers `superseded`
  in silence. Wait for the stop's answer before asking, and ask once more on `superseded`
  (`SoundListener`, `SoundSearcher`). A channel's last events may also come after the
  command's answer: forget the call's number when it ends.
- A task that lands later (a download, an analysis) must not take the selection by
  itself: the inspector closes the field being typed in and the next letters become
  shortcuts (`s` cuts, `t` adds a title). Ask `isStillFollowed` or only show a notice.
- Checking the Sounds tab without the sites (debug builds only): `KADR_SOUND_SITES_PORT`
  names a server on 127.0.0.1 where each site is a folder; a closed port plays the lack
  of a connection. Use a new port to test a slow download (answers are kept per address).
- Driving the desktop app through DevTools: send `Emulation.setFocusEmulationEnabled`
  first when testing the keyboard, since the window may not have the focus.
- **Never prepare sound ahead through `PlaybackSound::mix_range`** (decision 0077): it
  holds the mixer while it decodes, and a clip played faster, backwards or with effects
  is decoded whole (Play elsewhere waited 15 s for an hour of sound). Use
  `prepare_where_playhead_rests` or `prepare_after`. The playback sound is an
  `OpenProjectSound` in both apps: take it together with the project's snapshot
  (`open_project_and_its_sound`).
- Thumbnails and waveforms are kept on disk (`kadr-engine/src/overview_cache.rs`): bump
  `OVERVIEW_VERSION` when they are made differently, and read a file for an overview
  through `SourceFingerprint::reading_one_version`, or one replaced meanwhile keeps its
  old picture under its new name. Tests use a temporary folder, never the user's.
- `ProxyJobs` has two threads: ask `ProxyBoard::is_busy_with` before queueing, and change
  the board and tell its states only through `ProxyShared::change_board`, or the page
  hears them out of order and a stop is lost.
- `render_preview_frame` takes a kind: `quickStill` is asked only by
  `preview/stillFrames.ts`, and is always followed by the exact frame, even when it fails.
- When a fix is taken out to see its test fail, put the old code back exactly: a similar
  edit can let the test pass and prove nothing.
- vitest on a busy computer: rerun with `--maxWorkers=2`. A Rust concurrency test that
  fails only then may be a real race: run its program in a loop.
- **A page that plays a sound from memory** (a `blob:` address) needs `media-src 'self'
  blob:` in its `tauri.conf.json` security policy. `vite dev` applies no policy, so the
  fault shows only in the built app: check with the built page served under the policy.
- **File names on Android are limited to 255 bytes, not characters**: a name built from a
  title found on the internet is cut by bytes (`LONGEST_FILE_STEM_IN_BYTES`).
- `setAllTracksMuted` is no longer the phone's speaker: it silences the main track
  (`editorSession.toggleVideosSound`). A new way of muting a track there must change
  `isAnotherSoundMuted` too.
- A `BottomSheet` whose heading is a field must stay pullable by it: a finger is left to
  the field only while it is focused, and the field and tabs need `touch-action`.
- **A sheet that closes by itself on the phone** closes under a finger: count every
  `pointerdown` on it as something else being done (`SoundFinder.noteTouch`), and never
  close within half a second of the tap that asked.
- **What lands late carries a moment that may be gone**: a sound asked for at a time cut
  out meanwhile lengthens the video with black (`start_still_in_video`).
- **The moving tiles are shared** (decisions 0154 and 0155): `apps/desktop/src/lib/transitions/`
  (`transitionDrawing.ts`, `tileClock.ts`, `cutFrames.ts`, `cuts.ts`) and `titles/`
  (`tilePlayer.ts`, `tileWords.ts`, `titleMotion.ts`) are imported by the phone. Keep them
  free of packages and `.svelte` imports, and run both front ends' tests after a change.
- A Svelte `$effect` that calls a function returning early follows only what was read
  before the return: read what it must follow in the effect itself (`void wantedFrame`).
- `playback.playStretch` plays a part of the edit once and rests where it is told; a
  pause, a seek or Play ends it. A new way of starting playback goes through `play`. A
  tool that acts at the playhead asks `playback.isShowingStretch`: the stretch moved it,
  not the person.
- The desktop library's header has no room to spare at 248 px (windows up to 1360 px
  wide): measure `scrollWidth` against `clientWidth` with the Media tab open, in French
  and in English. A scrolling grid of tiles has `scrollbar-gutter: stable`.
- Driving the app from a script after edits: once Vite has reloaded the page, the modules
  have `?t=` addresses. Import the address found in
  `performance.getEntriesByType("resource")`, or the script gets a second copy of the
  editor's state.
- **Placing with the mouse on the desktop's preview** (decision 0159): `placeTool.trial`
  is the edit letting go will send, and the preview draws it without making it. A new
  overlay on the preview that shows a clip's own place hides or follows while it is set,
  and asks for its place again afterwards, as the blur boxes do. `alignmentGuides.ts`,
  `pictureGestures.ts` and `canvasElements.ts` (`apps/desktop/src/lib/preview/`) are
  shared with the phone: keep them free of packages and of the desktop's state.
- **Line up a clip's own place, not where it is drawn**: an animation, a transition or a
  stabilisation draws it beside its place at that moment, and a title "centred" on what
  is drawn is saved off centre. Guides take `restingBounds`
  (`ClipSourcePlacement::resting_bounds`), handles and boxes the drawn matrix.
- **A pointer's capture can be lost with the button still down** (`lostpointercapture`):
  never end a drag on it. Listen for moves and the release on the window, and end on
  `pointercancel` or a move whose `buttons` no longer hold the button.
- `100vh` and `100vw` inside the desktop's `body` are multiplied by the interface size
  (CSS `zoom`): divide them by `var(--interface-scale, 1)`, as `Dialog.svelte` does.
- Driving the running desktop app on a loaded computer: a hidden window's page gets idle
  priority and may not run at all. Start it with `--disable-renderer-backgrounding
  --disable-backgrounding-occluded-windows` in `WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS`.
- **Loops the compiler turns into vector instructions** (`kadr-vision`, decision 0079):
  name each array of sums separately and fill them in one plain `for index in 0..COUNT`
  over zipped slices. The same sums in an array of arrays, or in a function generic over
  the number of templates, ran twice as slow. Time old and new code in one program
  before keeping such a change.
- **New images cost more than their arithmetic** on Windows: a 640 × 360 pyramid took
  700 µs in new memory and 100 µs in memory already there. In an analysis, fill spent
  frames again (`refill`, `take_spent_frame`).
- **The analyses' threads** (`region_tracking/passes.rs`, `stabilization/frame_motions.rs`)
  are scoped threads with bounded channels, never rayon's global pool. A new step looks
  for a stop before each frame, hands an error on, and ends when the next thread is gone:
  test it with `test_media::DrawnVideo`, whose `is_open()` tells whether a thread still
  holds the video.
- **An analysis opens its video with `open_video_source_for_analysis`** and a limit of
  decoding threads, never with `open_video_source_as_described`: FFmpeg starts one per
  hardware thread, and the preview's frames then took up to twice as long.
- **Tracking images are bounded by their width only**: a portrait video's are 2.25 times
  larger than a landscape one's. Give figures per frame (memory, chunk length) for both.
- **Measuring the preview while something else runs**: set `RAYON_NUM_THREADS=1`, as the
  app's preview thread does, and look at the 95 % figure as well as the median. A
  processor affinity mask imitates a small processor for FFmpeg, not for Rust's
  `available_parallelism` on Windows.
- The mobile `editorSession.view` is `$state.raw` (decision 0127), as on the desktop:
  always give it a new view, never change the one shown in place, or nothing is drawn
  again.
- **What an export costs on a phone** is in its log line (`adb logcat -s Kadr`,
  `mediacodec/writing_report.rs`): read it before making an export quicker. Two ideas
  that looked sure (16 sound frames ahead, waiting on the encoder's free buffer) showed no
  gain on the emulator and were not kept.
- The phone's sound output is stopped with `SoundPlayer.stop()` (awake 15 s more) or
  `rest()` (suspended at once): use `editorSession.pauseAndRest()` where the app is hidden
  or the project left. Every touch calls `stop()` again: what a pause plans must not be
  cancelled by the next one (`restNumber`), or the phone's audio never rests.
- Android's `grep` does not know `\|` in a basic expression: in `adb shell`, use
  `grep -E 'a|b'`, or a test's output silently disappears.
- A session's scratchpad is shared by all the agents it starts: each works in a folder of
  its own there.
- **Ready looks** (decision 0158) are recognised by their file's name,
  `kadr-look-<id>.cube`: never change the id or the figures of a released look, give a
  better version a new id. The apps' list is `apps/desktop/src/lib/color/readyLooks.ts`.
  Look at the example `look_contact_sheet` after a change.
- **Look tiles** show the clip's exact frame with its blurs, from the proxy when it is
  ready: never the closest keyframe, or a hidden face shows beside its blur. The project's
  view does not say where a tracked blur's box is on each frame: a picture the front end
  keeps of a blurred clip depends on the view's `revision`.
- An edit that records nothing must not offer *Undo*: `undoActionFor` takes the last step
  for the one just made, and would undo the change before. Have the back end say how much
  changed (`changedClipCount`).
- A choice compared with what the clip has (a tile already chosen) is compared inside the
  queue (`applyChange`, `sendChange`, `editInTurn`), once the edits before it are
  answered: compared at the click, the second of two quick clicks was dropped.
- On the phone, a button in a notice must be above an open sheet's backdrop
  (`EditorNotice.svelte`, `.over-sheets`), or the touch closes the sheet instead.
- **Exports run on several threads** (decision 0075, `export/video_pipeline.rs`): put work
  in the thread of its step. A new thread stops when its channel closes and ends before
  `write_video` returns. Never share one picture's loop among the cores (rayon) there: on
  a busy computer it is two to four times slower than one core.
- **A decoder is handed over from clip to clip, never shared** (`export/open_sources.rs`),
  and kept idle only while a clip still to come shows its file (never on a phone). A clip
  that starts at the beginning of its file gets a new one: in `.ts` and `.mpg` files a
  jump could land after the moment asked for. Test such changes with the mock `LateJumps`,
  and by hand on a real `.ts`.
- **A long clip's decoding waits for the mix on a thread of its own**, never in one of the
  pool's threads (the export would block for good), and never on Android, where a waiting
  decoder is taken for one that stopped answering.
- Long work on a sound goes through `MediaBackend::stream_audio_segment_while` or
  `ClipSoundRecipe::render_while`, so that a cancellation stops it at the next piece.
- The preview's thread closes the files kept for later clips two seconds after the last
  frame asked (`wait_for_preview_request`): a new way of keeping files open there must
  close them too, or the user cannot move or delete them.
- Renderers alive together share one GPU device, except on OpenGL. Never keep it in a
  static (closing it as the program ends crashed); only the driver's instance is kept.
- Frames given to `FrameRenderer::start_frame` are finished in order; one that fails is
  drawn again with `render_frame_with_transitions`.
- **Measuring on a busy computer:** the clock can say anything (a cancel took 1 to 64 s,
  the original's too). Compare processor time (`GetProcessTimes`) as well, alternate the
  programs, and run a renamed copy of each to see what is only noise.
- FFmpeg gives each filter graph one thread per processor: build sound filters through
  `ffmpeg/sound_filters.rs`, or 2 s of sound take over a second on a busy computer.
- Opening a file with FFmpeg examines it (hundreds of ms in 4K): open streams through
  `ffmpeg/known_files.rs`, which remembers what was found under the path, length and date.
- **What a file is read for** is a `ReadingPurpose` (`ffmpeg/video_source.rs`): whole
  pictures, an analysis with a limit of threads, the preview, a proxy. A new way of
  reading adds a purpose; it never changes the frame given for a time.
- An FFmpeg jump can land after the moment asked for (it goes by decoding times):
  `jump_to` tries again from earlier (`LATE_JUMP_MARGINS_IN_MICROSECONDS`). Check any
  change with `kadr-media/tests/reading_paths.rs`, which covers MP4, AVI, MPEG-TS and
  MPEG-PS.
- After a jump, an MPEG-PS file goes on from the middle of a compressed sound frame, which
  the decoder refuses: `SegmentDecoder::send_packet` passes over damaged packets, and only
  a range damaged from end to end is an error.
- AVI gives no time to show frames at: with B-frames its first frame starts after zero,
  and it refuses a jump before its first keyframe. The last frames of AVI and MPEG-PS
  files have no time at all: take frame times from `FrameTimes` (`time_conversion.rs`),
  never `timestamp().unwrap_or(start)`.
- The preview's source keeps the frames it passes while someone steps back (192 MB shared
  by all videos). Anything else that opens a preview or proxy source and asks for times
  going back (thumbnails, reversed clips) calls `expect_no_step_back()`. Memory returns to
  the system only when the video is closed.
- `open_video_source_for_preview` gives pictures larger than Full HD smaller on the
  computer too, and `quick_frame_near` gives the keyframe before: neither is for an
  export, an analysis or Claude's pictures.
- Making pictures smaller uses rayon: keep it on the reading thread, as the preview does,
  or it takes processors from the decoder. Measure averages as well as medians: a median
  hides the decoder's waits.
- **Exports that copy what is not edited** (decision 0160, `export/copying/`): whether a
  frame shows a video's picture as it is is asked of the frame composer itself
  (`unchanged_frames.rs`). A new effect applied **after** it (by the renderer alone, by the
  encoder) must be told there, or it is lost where a video is copied. A clip with a blur
  that is on is never copied: keep it so. When a copy fails, the whole export is made again
  without copies: look for its warning in the report before saying that copies work.
- **Copied and encoded pictures share one description of the track**, whose settings are
  renumbered (`kadr-media/src/compressed_video/`). Check a change there with several
  decoders and with seeks (FFmpeg in software and with NVIDIA's decoder, a browser), against
  the ordinary export, picture by picture: a wrong number shows as a frozen or grey
  picture in one player only.
- **An encoder's flags are set together**: Kadr's `set_flags(GLOBAL_HEADER)` had taken away
  libx264's closed groups of pictures, and the keyframes of its exports were not real
  starting points. Give `CLOSED_GOP | GLOBAL_HEADER`.
- **Times of copied pictures on Android** come from `first_moment_on_screen`
  (`mediacodec/media_time.rs`), never from the extractor's raw times. The extractor jumps to
  the keyframe *decoded* before a time, which may be shown after it: `compressed_source.rs`
  tries again from earlier. Android's own HEVC encoder makes only its first picture stand
  alone, so what it wrote can be copied from its beginning only.
- **Encoding the sound (AAC) is most of an export that copies everything** (1.2 s of 1.7 for
  a minute): it runs in the encoding thread, after each stretch of pictures. A thread of its
  own is the next thing to try before making the copies themselves quicker.
- An effect that reads fields of an object replaced at every change (`tool.choices`) runs at
  each change of any field: derive a text of what it depends on first
  (`ExportChoicesPanel.svelte`, `copyQuestion`).
- `TaskStop` on a Git Bash script can leave the script running on Windows: check with
  `Get-CimInstance Win32_Process` before starting one that writes the same files.
