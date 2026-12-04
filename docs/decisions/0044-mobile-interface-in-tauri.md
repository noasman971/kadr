# 0044. Mobile interface: on the emulator, the preview's frames do not fit through Tauri's web view

- Status: Proposed: the owner decides, after the same measurement on a phone
- Date: 2026-12-04

## Context

Phase 9 needs a mobile interface on the same Rust engine. The owner's plan
(docs/status.md, "The owner's decisions of 2026-11-27"): a half-day trial of a
minimal Tauri 2 Android app showing the engine's preview frames; if it is not
smooth, the mobile interface moves to Flutter with `flutter_rust_bridge` (or
Kotlin).

The trial app is `apps/mobile` (docs/android.md, "Tauri app (trial)"). The engine
renders a frame as YUV 4:2:0 planes in the back end; the page receives the bytes and
draws them with WebGL. A measurement harness times every step of every frame on the
device's own clock, and pass criteria were set before measuring (docs/android.md,
"Pass criteria"):

| Criterion | Limit |
|---|---|
| Playback: frames shown in their slot | ≥ 95 % |
| Playback: p95 interval between frames | ≤ 40 ms at 30 fps |
| Scrubbing: p95 from request to frame displayed | ≤ 150 ms |
| The cost Tauri adds (IPC both ways, decoding the bytes, WebGL upload and draw), p95, in playback and in scrubbing | ≤ 10 ms |

The preview area's own size decides: 1080 × 1475 device pixels on the emulator's
1080 × 2400 screen.

## Data

On the Android emulator, and the same app on Windows for comparison
(docs/android.md, "Measurements", has the conditions and every number). The
emulator: an x86_64 Android 16 image with 6 virtual CPUs on an
Intel Core i5-12400, H.264 decoded by the emulator's virtual decoder on the PC, the
engine's CPU renderer, the web view drawn by SwiftShader on the PC's processor. Two
test videos, three cold-start runs per video and variant, 150 frames of playback and
30 jumps per size.

- **No criterion passed, in any run, at either size.** At the preview area's size:
  11 to 22 of 30 fps, 0 to 3 % of frames on time, p95 interval 83 to 183 ms,
  scrubbing p95 0.73 to 1.23 s, Tauri's cost p95 92 to 235 ms in playback and 28
  to 92 ms in scrubbing. Six more runs with the final build, the same evening on a
  busier PC, met none either and were slower in every step, the engine included:
  the emulator's absolute numbers move with the PC's load, its comparisons less.
- **The engine alone misses on the emulator**: 31 to 72 ms per frame (p50) during
  playback, 0.36 to 0.68 s per jump (p50, decoding from the previous keyframe two
  seconds earlier). This part says little about a phone (hardware decoder, GPU
  renderer) and nothing about Tauri.
- **Tauri's cost is the bytes.** A request reaches the back end in 2 to 5 ms (p50).
  The frame coming back costs about 3 ms + 15 ms per MB through the app's own URI
  scheme, and 6 ms + 18 ms per MB through `invoke`, measured alone (one frame at a
  time while scrubbing); during playback, with two frames on their way, two to three
  times as much. The frame at the preview area's size is 0.98 MB (1080p video) to
  1.83 MB (vertical video): 18 to 32 ms alone through the URI scheme (22 to 43 through
  `invoke`), against a 10 ms limit. WebGL's upload and draw add 2 to 5 ms (p50)
  alone, on SwiftShader.
- **Two cheap variants inside Tauri, one kept.** Fetching frames from the app's own
  URI scheme instead of `invoke` (one request instead of `postMessage`, an `eval`
  and a fetch) took 3 to 10 ms off each frame and played faster (17 to 22 fps
  instead of 11 to 15 at the preview size, up to 30 fps at half): it is now the
  default. Asking three frames ahead instead of two made each transfer longer and
  played no faster: the path is limited by throughput, not latency. Neither brings
  Tauri's cost near 10 ms; at half the size alone it stays at 14 to 40 ms (p95).
- **Windows, for comparison** (the same app built for the PC, the same harness,
  FFmpeg, the GPU renderer on an RTX 4060, WebView2): 30 of 30 fps with every frame
  on time and jumps within 150 ms (p95), for both videos and both transports, the
  engine taking 3 to 6 ms a frame. **Tauri's cost still failed** at the preview
  size: 11 to 14 ms (p95) for a 0.57 MB frame, 18 to 25 ms for 1.24 MB. A frame
  costs about 1.4 ms + 10 ms per MB there: the emulator's web view, on the same
  processor, costs only 1.5 to 2 times that. Moving the bytes is slow in every web
  view; a fast engine hides it within a 33 ms frame.
- **Start and size**: 3.6 to 4.8 s from `am start` to the first frame drawn
  (SwiftShader makes this pessimistic), 214 to 255 MiB of memory after a measurement
  (total PSS: the app 129 to 157 MiB, the web view's renderer 85 to 100 MiB), an
  installed APK of 20.5 MB.

What the emulator cannot tell: the engine's time on a phone, the WebGL upload on a
real GPU, the start time, and how fast a phone's processor copies the bytes (its
fastest cores are somewhat slower than the PC's, the others much slower, and it
heats up). The phone run, with the same command, decides.

## Options considered

1. **Tauri as is**: the interface in Svelte, frames through the web view (the frame
   protocol). One front end language with the desktop app, the trial app exists.
   On the emulator every frame costs 18 to 32 ms of IPC at the preview size before
   it is drawn, two to three times the limit. On Windows it plays smoothly anyway,
   because the engine is fast. The cost grows with the picture and the frame rate:
   a larger preview (a tablet) or 60 fps make it worse, and it takes time the
   engine would need for effects and more tracks.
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
-Abi arm64-v8a`). Then:

- **If every criterion passes on the phone at the preview area's size**: keep Tauri
  as is (option 1), with the frame protocol.
- **If playback and scrubbing pass but Tauri's cost does not**, as on Windows:
  Tauri as is can carry a first mobile version, with option 2 as the known way
  out before effects, several tracks or 60 fps reach the phone's preview. The
  owner judges whether that headroom matters now.
- **If the engine alone is fast enough but playback fails**, which the emulator's
  numbers predict: keep the preview's frames out of the web view.
  Try option 2 first, as a half-day trial with the same harness: it keeps one front
  end language, and the data shows only the bytes are the problem, not the web view
  as an interface (requests take 2 to 5 ms, touch worked). If the surface cannot be
  made to behave under the web view, or the web view's own interface is not smooth
  or starts too slowly on the phone, move to option 3, Flutter with
  `flutter_rust_bridge`, as the owner planned. Option 4 only if iOS is dropped.
- **If the engine alone misses** (more than 33 ms per frame at the preview size, or
  jumps slower than 150 ms): no interface fixes it. Engine work comes first: a
  smaller preview picture, proxies on the phone (decision 0055), decoders kept open,
  showing the nearest keyframe first while scrubbing.

## What would change it

- The phone keeping Tauri's cost under 10 ms (p95) at the preview size: option 1.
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
