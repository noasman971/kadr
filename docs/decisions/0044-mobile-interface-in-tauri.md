# 0044. Mobile interface: Tauri's preview frames, measured on the emulator; the phone decides

- Status: Proposed: the owner decides, after the same measurement on a phone
- Date: 2026-12-04, revised 2026-12-10 after a review (pipeline depth, what the
  Tauri cost criterion measures, the phone run's conditions)

## Context

Phase 9 needs a mobile interface on the same Rust engine. The owner's plan
(docs/status.md, "The owner's decisions of 2026-11-27"): a half-day trial of a
minimal Tauri 2 Android app showing the engine's preview frames; if it is not
smooth, the mobile interface moves to Flutter with `flutter_rust_bridge` (or
Kotlin).

The trial app is `apps/mobile` (docs/android.md, "Tauri app (trial)"). The engine
renders a frame as YUV 4:2:0 planes in the back end; the page receives the bytes and
draws them with WebGL. A measurement harness times every step of every frame on the
device's own clock, against pass criteria set after a first exploratory round on the
emulator and before the recorded rounds (docs/android.md, "Pass criteria"):

| Criterion | Limit |
|---|---|
| Playback: frames shown in their slot | ≥ 95 % |
| Playback: p95 interval between frames | ≤ 40 ms at 30 fps |
| Scrubbing: p95 from request to frame displayed | ≤ 150 ms |
| The cost Tauri adds (IPC both ways, decoding the bytes, WebGL upload and draw), p95, in playback and in scrubbing | ≤ 10 ms |

The preview area's own size decides: 1080 × 1475 device pixels on the emulator's
1080 × 2400 screen.

The first three criteria are what the user sees: the report calls them **smooth**
(playback and scrubbing). The fourth is different. Tauri's cost is each frame's
delay (both legs of the IPC, reading the answer, the upload and draw, and in
playback whatever else the page does meanwhile), not throughput taken from the
engine: during playback the transfer runs on the web view's threads while the
preview thread renders the next frame. It failed even on Windows with an RTX 4060
(11 to 25 ms) while every frame there was on time, and in every emulator run (11 ms
at the least), both on a desktop processor faster than a phone's: **at these frame
sizes, "every criterion passes" is practically out of reach**, and the fourth
criterion reads as the headroom left for heavier previews.

Playback asks for a fixed number of frames ahead (2 in the first rounds). It then
shows at most that many frames per round trip, so the share on time falls from most
frames to almost none once the round trip passes that many slots (67 ms at 30 fps
for 2): a verdict near that edge says more about the player's depth than about
Tauri. The harness measures 2, 3 and 4 ahead, and the depth that plays best counts.

## Data

On the Android emulator, in two rounds (2026-12-04, and 2026-12-10 after a review),
and the same app on Windows for comparison (docs/android.md, "Measurements", has
the conditions and every number). The emulator: an x86_64 Android 16 image with 6
virtual CPUs on an Intel Core i5-12400, H.264 decoded by the emulator's virtual
decoder on the PC, the engine's CPU renderer, the web view drawn by SwiftShader on
the PC's processor. Two test videos, three cold-start runs per video and variant,
150 frames of playback; 30 jumps per size on 2026-12-04, 100 on 2026-12-10.

- **No criterion passed, in any run, at either size, in either round**, and no run
  was smooth. At the preview area's size, on 2026-12-04: 11 to 22 of 30 fps, 0 to
  3 % of frames on time, p95 interval 83 to 183 ms, scrubbing p95 0.73 to 1.23 s,
  Tauri's cost p95 92 to 235 ms in playback and 28 to 92 ms in scrubbing. On
  2026-12-10, at 2, 3 and 4 frames ahead: 8.5 to 17.8 fps, at most 1 % on time,
  scrubbing p95 0.65 to 1.82 s, Tauri's cost p95 25 to 212 ms in playback and 17 to
  134 ms in scrubbing.
- **The engine alone misses on the emulator**: 31 to 77 ms per frame (p50) during
  playback, 0.34 to 0.68 s per jump (p50, decoding from the previous keyframe two
  seconds earlier). It is the limit there: asking 3 or 4 frames ahead instead of 2
  did not raise the frame rate (8.5 to 17.0 fps against 10.6 to 17.8), because the
  engine, the web view and SwiftShader share the PC's processor. This part says
  little about a phone (hardware decoder, GPU renderer) and nothing about Tauri,
  and the emulator cannot tell which depth a phone needs.
- **Tauri's cost is the bytes, and how much per byte depends on the sitting.** A
  request reaches the back end in 2 to 5 ms (p50). The frame coming back alone
  (one at a time while scrubbing, through the app's own URI scheme) cost about
  3 ms + 15 ms per MB on 2026-12-04 (6 ms + 18 ms per MB through `invoke`), and
  1.7 ms + 4.8 ms per MB on 2026-12-10, with only this emulator running on the PC:
  6 to 42 ms for the preview area's frame (0.98 MB for the 1080p video, 1.83 MB for
  the vertical one), depending on the sitting. During playback, with frames on
  their way and the page busy, it costs two to three times as much. WebGL's upload
  and draw add 2 to 7 ms (p50) alone, on SwiftShader. Tauri's cost (p95) stayed
  above 10 ms in every run, 11 ms at the least (a half-size frame alone).
- **Cheap variants inside Tauri.** Fetching frames from the app's own URI scheme
  instead of `invoke` (one request instead of `postMessage`, an `eval` and a
  fetch) took 3 to 10 ms off each frame and played faster on 2026-12-04 (17 to 22
  fps instead of 11 to 15 at the preview size, up to 30 fps at half): it is the
  default. More frames ahead did not help on the emulator (see above). The
  renderer settings the review suggested (no preserved drawing buffer, textures
  updated with `texSubImage2D`) made the upload and draw slower on SwiftShader
  (11.5 to 14.2 ms instead of 7.8 to 10.2 for the 1.83 MB frame in playback): not
  kept, and untested on a real GPU.
- **Windows, for comparison** (the same app built for the PC, the same harness,
  FFmpeg, the GPU renderer on an RTX 4060, WebView2): 30 of 30 fps with every frame
  on time and jumps within 150 ms (p95), for both videos and both transports, the
  engine taking 3 to 6 ms a frame. **Tauri's cost still failed** at the preview
  size: 11 to 14 ms (p95) for a 0.57 MB frame, 18 to 25 ms for 1.24 MB. A frame
  costs about 1.4 ms + 10 ms per MB there: the emulator's web view, on the same
  processor, cost 1.5 to 2 times that on 2026-12-04 and half of it on 2026-12-10.
  Moving the bytes takes time in every web view; a fast engine hides it within a
  33 ms frame.
- **Start and size**: 2.8 to 6.0 s from `am start` to the first frame drawn
  (SwiftShader makes this pessimistic), 214 to 292 MiB of memory after a
  measurement (total PSS, the app and the web view's renderer), an installed APK
  of 20.5 MB.

What the emulator cannot tell: the engine's time on a phone, the WebGL upload on a
real GPU (and which renderer settings suit it), the start time, how fast a phone's
processor copies the bytes (its fastest cores are somewhat slower than the PC's,
the others much slower, and it heats up), and how many frames ahead a phone should
ask for. The phone run, with the same command, decides.

## Options considered

1. **Tauri as is**: the interface in Svelte, frames through the web view (the frame
   protocol). One front end language with the desktop app, the trial app exists.
   On the emulator a preview-size frame alone costs 6 to 42 ms of IPC before it is
   drawn, depending on the sitting, against 10 ms for all of Tauri's cost. On
   Windows it plays smoothly anyway, because the engine is fast. In playback the
   transfer runs beside the engine's
   next frame, so it costs smoothness only when the round trip outgrows the frames
   asked ahead or the processor runs out (the copies use processor time and
   battery the engine shares on a phone); it adds directly to every scrubbing
   jump, which waits for one frame. It grows with the picture and the frame rate:
   a larger preview (a tablet) or 60 fps make it worse.
2. **Tauri with a native preview surface**: the interface stays in the web view,
   but the engine draws the preview itself into an Android `Surface` (a
   `SurfaceView` under a transparent part of the page, through the NDK's
   `ANativeWindow`); the page only sends commands, which cost 2 to 5 ms. Keeps
   Svelte and the desktop app's habits, removes the bytes from the IPC by
   construction. Unproven: a Tauri plugin in Kotlin must place the surface, keep it
   aligned with the page when it scrolls or resizes, and let touches reach the page;
   iOS (phase 10) needs the same in Swift.
3. **Flutter with `flutter_rust_bridge`**: the interface rewritten in Dart; the
   preview in a Flutter `Texture` whose `Surface` the engine draws into natively
   (the bytes never cross Dart). A proven path for video apps, one interface for
   Android and iOS. A second interface language beside the desktop's Svelte, a new
   toolchain, and the same native surface work as option 2.
4. **Kotlin (Jetpack Compose)** with the engine through JNI: the most native, a
   `SurfaceView` directly. Android only: iOS would need a third interface.

Every option but the first needs the same native piece: the engine drawing into an
Android `Surface`. It is independent of the interface chosen.

## Recommendation

Run the phone measurement first (`scripts/run-android-trial.ps1 -Serial <phone>
-Abi arm64-v8a`: 2, 3 and 4 frames ahead, three cold starts each, with a pause
between measurements and the phone's heat recorded). Judge each preview size at the
depth that plays best. Then:

- **If playback and scrubbing are smooth at the preview area's size** (the first
  three criteria), as on Windows: keep Tauri as is (option 1), with the frame
  protocol and that depth. Tauri's cost will most likely stay above 10 ms (it did
  on Windows): that is the headroom, not a failure. Option 2 is the known way out
  if effects, several tracks or 60 fps later stop the phone's preview playing
  smoothly; the owner judges whether that headroom matters now. Every criterion
  passing as well is not expected at these frame sizes.
- **If the engine alone is fast enough but playback fails at every depth**: keep
  the preview's frames out of the web view. The emulator cannot tell whether this
  happens: its engine was not fast enough, and the only run with a fast engine
  (Windows) played smoothly. Try option 2 first, as a half-day trial with the same
  harness: it keeps one front end language, and the data shows only the bytes are
  the problem, not the web view as an interface (requests take 2 to 5 ms, touch
  worked). If the surface cannot be made to behave under the web view, or the web
  view's own interface is not smooth or starts too slowly on the phone, move to
  option 3, Flutter with `flutter_rust_bridge`, as the owner planned. Option 4
  only if iOS is dropped.
- **If the engine alone misses** (more than 33 ms per frame at the preview size, or
  jumps slower than 150 ms): no interface fixes it. Engine work comes first: a
  smaller preview picture, proxies on the phone (decision 0055), decoders kept open,
  showing the nearest keyframe first while scrubbing.
- **If scrubbing alone misses** while the engine's own time per jump is within
  150 ms: the transfer is to blame (it adds directly to a jump), as in the second
  case.

## What would change it

- The phone keeping Tauri's cost under 10 ms (p95) at the preview size, which
  Windows did not: option 1 with room for heavier previews.
- The phone smooth only when hot or cool, or at one depth only by a hair: measure
  again (the script records the heat of every measurement) before choosing.
- A Tauri or Android web view version that hands binary data to the page without
  copying it through Java (a shared buffer, or a transferable from the app): measure
  again with the same harness.
- The native surface under Tauri's web view proving fragile (gaps while scrolling,
  touches lost, z-order bugs on some phones): option 3 directly.
- The owner preferring one interface for Android and iOS over keeping Svelte:
  option 3 directly.

## Consequences

- `apps/mobile` stays a trial until the owner decides; its frame protocol
  (`frame_protocol.rs`) is the default transport, `invoke` stays measurable
  (`-Transport invoke`).
- Unless the phone plays smoothly with frames through the web view, phase 9 needs
  the engine to draw into an Android `Surface` (Rust, JNI, `ANativeWindow`) before
  the mobile interface can show the preview smoothly, whichever interface is
  chosen.
- The scrubbing criterion depends on the engine (decoding from the previous
  keyframe), not on the interface: it has to be met on the phone in every option.
