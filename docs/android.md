# Android

Kadr's engine is written once and runs on desktop and on Android phones. This page
explains how to build the engine for Android, what works there today and what is
left. The Android **app** (Tauri 2, touch interface, `apps/mobile`) has started as a
trial that shows the engine's preview frames: see "Tauri app (trial)".

## What runs on Android

| Crate | On Android |
|---|---|
| `kadr-core` | Builds and runs as is: no platform code |
| `kadr-vision` | Builds and runs as is: plain Rust arithmetic |
| `kadr-render` | `wgpu` picks Vulkan, or OpenGL ES when the phone has no usable Vulkan driver; the CPU renderer is the fallback |
| `kadr-media` | The MediaCodec backend (`mediacodec` feature, [decision 0042](decisions/0042-mediacodec-through-the-ndk.md)) instead of FFmpeg: probing, hardware decoding, sound at any speed, H.264 and AAC export, still pictures. Its tests run on the emulator (see "Running the tests on the emulator or a phone") |
| `kadr-engine` | Builds without FFmpeg and without speech recognition, with the `mediacodec` feature (`--no-default-features --features mediacodec`); `create_platform_media_backend()` then gives the MediaCodec backend. The rest builds as is (export, preview, proxies, blur tracking, stabilisation, silence removal, subtitle files): it reads and writes media only through the `MediaBackend` traits |
| `kadr-speech` | Not built yet: whisper.cpp does not build for Android as is (see "Speech recognition" below) |
| `kadr-cli`, `kadr-mcp`, `kadr-tools` | Desktop only |

The oldest supported Android is **Android 9 (API level 28)**; see
[decision 0041](decisions/0041-minimum-android-api-level.md). Media backend features:
[decision 0040](decisions/0040-media-backend-features.md). Speech recognition feature:
[decision 0043](decisions/0043-speech-recognition-is-an-engine-feature.md).

## Setting up the toolchain (Windows)

Everything below is free. About 3 GB on disk with Android Studio's SDK.

1. **Android SDK.** Install [Android Studio](https://developer.android.com/studio),
   which puts the SDK in `%LOCALAPPDATA%\Android\Sdk`, or only Google's
   [command-line tools](https://developer.android.com/studio#command-line-tools-only)
   unpacked into `%LOCALAPPDATA%\Android\Sdk\cmdline-tools\latest`.
2. **Android NDK** (C toolchain and system libraries for Android), version r28 or
   newer (16 KB page alignment, required by Android 15 phones). Kadr is tested with
   **r30 (30.0.16248370)**. Either:
   - Android Studio → *Settings* → *Languages & Frameworks* → *Android SDK* →
     *SDK Tools* → *NDK (Side by side)*; or
   - the command-line tools (version 23 replaced `sdkmanager` by `android sdk`):

     ```powershell
     & "$env:LOCALAPPDATA\Android\Sdk\cmdline-tools\latest\bin\android.exe" --sdk="$env:LOCALAPPDATA\Android\Sdk" sdk install ndk/30.0.16248370
     ```

3. **Tell the tools where they are** (user variables, then open a new terminal):

   ```powershell
   [Environment]::SetEnvironmentVariable('ANDROID_HOME', "$env:LOCALAPPDATA\Android\Sdk", 'User')
   [Environment]::SetEnvironmentVariable('ANDROID_NDK_HOME', "$env:LOCALAPPDATA\Android\Sdk\ndk\30.0.16248370", 'User')
   ```

4. **Rust targets and `cargo-ndk`**: phones are `aarch64`; the emulator on a PC is
   `x86_64`.

   ```powershell
   rustup target add aarch64-linux-android x86_64-linux-android
   ```

   ```powershell
   cargo install cargo-ndk --locked
   ```

On Linux and macOS the steps are the same, with the SDK in `~/Android/Sdk` (Linux)
or `~/Library/Android/sdk` (macOS).

## Building

From the repository root:

```powershell
cargo ndk --target arm64-v8a --platform 28 build -p kadr-core -p kadr-vision -p kadr-render -p kadr-media -p kadr-engine --no-default-features --features kadr-engine/mediacodec --lib
```

- `--target arm64-v8a`: phones. Use `x86_64` for the emulator.
- `--platform 28`: the minimum API level (decision 0041).
- `--no-default-features`: leaves out FFmpeg and speech recognition (the engine's
  `ffmpeg` and `speech` features). **Forgetting it fails inside a build script**
  (`ffmpeg-sys-next`'s or `whisper-rs-sys`'s), with an error about FFmpeg,
  `libclang`, `stdbool.h` or CMake that does not mention Android.
- `--features kadr-engine/mediacodec`: the MediaCodec backend. Without it the engine
  builds, but `create_platform_media_backend()` answers that no backend was built in.
- `--lib`: the engine's tests decode and encode real files with FFmpeg on the
  development machine, so they are not built for Android.

Lint, document and link the test programs (linking checks that every system library
the code needs exists on Android):

```powershell
cargo ndk --target arm64-v8a --platform 28 clippy -p kadr-core -p kadr-vision -p kadr-render -p kadr-media -p kadr-engine --no-default-features --features kadr-engine/mediacodec --lib -- -D warnings
cargo ndk --target arm64-v8a --platform 28 clippy -p kadr-media --no-default-features --features mediacodec --all-targets -- -D warnings
cargo ndk --target arm64-v8a --platform 28 doc -p kadr-media -p kadr-engine --no-default-features --features kadr-engine/mediacodec --no-deps
cargo ndk --target arm64-v8a --platform 28 test --no-run -p kadr-core -p kadr-vision -p kadr-render -p kadr-media --no-default-features --features kadr-media/mediacodec
```

The MediaCodec backend's arithmetic (picture layouts, resampling, time stretch,
frame rates, rotations, AAC frame times) compiles on the development machine too, so
its tests run without a phone:

```powershell
cargo test -p kadr-media --no-default-features --features mediacodec --lib
```

CI runs all of these in the job "Android build (aarch64-linux-android)", with the NDK
preinstalled on GitHub's Linux runners. It builds the test programs but does not run
them: an emulator would take minutes to boot on every run and would test Google's
software codecs rather than a phone's. The job is **not a required check** of `main`
yet.

The engine's own tests decode real files with FFmpeg, so they run on the development
machine. To check that the engine, its tests and its documentation still build
without the default features, as Android builds it (CI's Linux "Build, lint, test and
docs" job does it too):

```powershell
cargo clippy -p kadr-engine --no-default-features --all-targets -- -D warnings
cargo test -p kadr-engine --no-default-features --lib
cargo doc -p kadr-engine -p kadr-media --no-deps --no-default-features
```

## Running the tests on the emulator or a phone

Rust test programs are ordinary command-line programs: built for Android, they run
in `adb shell` with the device's real codecs and GPU drivers.
`scripts/run-android-tests.ps1` builds the test programs of `kadr-core`,
`kadr-vision`, `kadr-render` and `kadr-media` (MediaCodec backend), copies them to
`/data/local/tmp/kadr-tests`, runs them one at a time and deletes them. With
`kadr-media`, it also writes a video with the desktop backend (B-frames, AAC encoder
delay) and checks that the phone reads it exactly: this needs FFmpeg set up for the
desktop build. Without it the script stops; `-WithoutDesktopMadeVideo` runs the
other tests and skips that one. The script sets `KADR_REQUIRE_DESKTOP_MADE_VIDEO` on
the device, so the test fails rather than skipping if the video does not reach it.

1. **A device.** Either a phone with USB debugging, or the emulator: create a virtual
   device in Android Studio's *Device Manager* (an x86_64 system image), then start it
   without a window:

   ```powershell
   & "$env:ANDROID_HOME\emulator\emulator.exe" -avd Medium_Phone_API_36.0 -no-window -no-audio -no-snapshot -gpu swiftshader_indirect -feature -Vulkan -port 5560
   ```

   `-feature -Vulkan` matters: with the emulator's Vulkan (in the default GPU mode
   and in `swiftshader_indirect`), `kadr-render`'s GPU tests crashed the emulator
   itself ("Failed to unbox VkDevice", then `device offline`). Without it, `wgpu`
   finds the emulator's OpenGL ES 3.0, which has no compute shaders: the GPU renderer
   refuses it (it asks for `downlevel_defaults` limits) and the GPU tests are
   skipped; the CPU renderer is tested. A port of your own (`-port 5560`) keeps clear
   of another emulator already running.
2. **Run the tests:**

   ```powershell
   ./scripts/run-android-tests.ps1 -Serial emulator-5560
   ./scripts/run-android-tests.ps1 -Abi arm64-v8a                 # a phone
   ./scripts/run-android-tests.ps1 -Packages kadr-media -TestArguments "beep --nocapture"
   ./scripts/run-android-tests.ps1 -Packages kadr-media -Release -TestArguments "decoding_speed --ignored --nocapture"
   ```

   `-Serial` is needed when several devices are connected. `-TestArguments` is one
   string, split on spaces on the device (`powershell -File` cannot pass an array).
   The last line measures 1080p encoding and decoding speed.
3. **Stop the emulator** you started, and only that one:
   `adb -s emulator-5560 emu kill`.

On the emulator (Medium Phone, API 36, x86_64, Windows host) every test passes, the
GPU comparisons skipped as said above; the 1080p measurement gave 106 frames per second encoding (`c2.android.avc.encoder`,
software) and 153 decoding and converting to Kadr's YUV pictures. A phone's hardware
codecs will differ: measure there before relying on these numbers. Nothing has been
run on API 28 to 30 yet (see "What is left").

`cargo-ndk` reads cargo's messages itself and prints no test program paths; the
script asks cargo again in `cargo ndk-env`'s environment. The snapshot test of
`kadr-core` (`insta`) compares with files in the source folder, which are not on the
device: its assertion is left out on Android, the rest of the test runs.

## Tauri app (trial)

`apps/mobile` is the start of the Android app: a Tauri 2 app (`org.kadr.mobile`,
product name "Kadr", Android 9 / API 28 and later) with a Svelte 5 front end built
for touch and a Rust back end, the crate `kadr-mobile`. Today it is the **trial**
that decides whether the mobile interface can stay on Tauri's web view: it opens a
video as a one-clip project (`assemble_project_from_files`) and shows the engine's
preview frames (`PreviewRenderer`, MediaCodec on Android, FFmpeg on a computer),
with:

- a preview drawn with WebGL from the frame's YUV planes (the desktop app's
  `yuvFrameRenderer`, decoder and icons, imported as `$desktop/...`, not copied);
- play / pause at the clip's frame rate, previous and next frame;
- a scrub bar dragged with a finger, and a timeline strip under it that follows the
  finger and zooms with a two-finger pinch;
- a *Measure* screen, and light and dark themes that follow the system.

### Building and running it

One command builds, signs, installs, copies videos and measures, on the emulator or
on a phone:

```powershell
./scripts/run-android-trial.ps1 -Serial emulator-5560                  # the emulator (x86_64)
./scripts/run-android-trial.ps1 -Abi arm64-v8a                         # a phone over USB
./scripts/run-android-trial.ps1 -Serial emulator-5560 -SkipInstall -Video C:\videos\phone.mp4
./scripts/run-android-trial.ps1 -Abi arm64-v8a -BuildOnly             # only the APK, no device
```

It needs what "Setting up the toolchain" lists (SDK, NDK in `NDK_HOME` or
`ANDROID_NDK_HOME`, the Rust target of the ABI), `JAVA_HOME` (Android Studio's
`jbr` folder), Node.js 20.19+ and, without `-Video`, FFmpeg's command line for the
two test videos it makes (20 s of detailed 1080p at 30 fps with B-frames and AAC,
and a vertical 1080 × 1920 one stored lying with a rotation, as phones record). The
device's screen must be on and unlocked: the web view only draws while it is shown.
The script's own help (`Get-Help ./scripts/run-android-trial.ps1 -Detailed`) lists
every option.

What the script does, to do it by hand:

1. `npx tauri android build --apk --target x86_64 --features web-inspector --ci`
   in `apps/mobile` (`--target aarch64` for a phone). This builds the front end and
   the Rust library with optimisations (about 10 minutes the first time), links the
   library into the Android project's `jniLibs` and runs Gradle. The APK is
   `src-tauri/gen/android/app/build/outputs/apk/universal/release/app-universal-release-unsigned.apk`.
   The first build downloads Gradle, the Android Gradle plugin, Kotlin and AndroidX
   (into `~/.gradle`) and installs the SDK platform the project compiles against.

   **Windows without Developer Mode** refuses the CLI's symbolic link ("Creation
   symbolic link is not allowed for this system") after the Rust build. The script
   then finishes the build itself: it copies the library where the CLI wanted the
   link, writes the app's configuration to `app/src/main/assets/tauri.conf.json` as
   the CLI does, and runs the CLI's Gradle build without the task that would build
   and link the library again, in `src-tauri/gen/android`:
   `.\gradlew.bat assembleUniversalRelease -PtargetList=x86_64 -PabiList=x86_64 -ParchList=x86_64 -x rustBuildUniversalRelease`
   (`aarch64`, `arm64-v8a` and `arm64` for a phone).
2. Sign it with the **debug key** (`zipalign -p 4`, then `apksigner` with
   `~/.android/debug.keystore`, password `android`, created with `keytool` if
   missing). Fine for a trial APK, never for a published one, which needs its own
   key, kept out of the repository.
3. `adb install -r` it (the script uninstalls first if an APK signed with another key
   is installed), start it once (`am start -n org.kadr.mobile/.MainActivity`), and
   `adb push` videos into its folder,
   **`/sdcard/Android/data/org.kadr.mobile/files/Movies`** (Tauri's `video_dir()`, the
   app's own external folder). `adb shell` can write and read there on every phone,
   and a release APK is not debuggable, so `run-as` (the app's private folder) is no
   option.

The app lists the videos of that folder (the *Videos* button) and opens the first
one when it starts. On a computer, `npm run tauri dev` in `apps/mobile` (port 1421)
runs the same app with FFmpeg; its folder is `trial` in the app's local data folder,
or `KADR_MOBILE_TRIAL_FOLDER`.

### Measuring

A measurement plays a fixed number of frames at the clip's frame rate, then jumps to
scattered times (scrubbing), first at the preview area's size in device pixels, then
at half of it. It starts:

- from the *Measure* screen;
- from a script: a file `measure-request.json` in the app's folder, read and deleted
  when the app starts (the script writes it and restarts the app);
- through Chrome DevTools (the `web-inspector` feature turns the web view's
  debugging on in release builds; `chrome://inspect`, or
  `adb forward tcp:9222 localabstract:webview_devtools_remote_<pid>`):
  `await window.kadrTrial.measure({ playbackFrames: 150 })`, and
  `window.kadrTrial.state()` for what the app shows.

The request (every field optional):

```json
{ "video": "trial-1080p30.mp4", "playbackFrames": 150, "scrubJumps": 30,
  "framesAhead": 2, "reportName": "emulator-1080p", "label": "Pixel 9, Android 16" }
```

The report is saved as `measurements/<reportName>.json` in the app's folder
(written to a `.partial` file, then renamed: a file with the final name is complete)
and its summary is logged: `adb logcat -s Kadr`. `adb shell cat` or `adb pull`
reads it. The script copies it to `%TEMP%\kadr-android-trial` and prints a table.

What is measured, for every frame (all in milliseconds unless said):

| Field | What it is |
|---|---|
| `waiting` | Time the request waited in the back end for the preview thread (requests are answered in order, one at a time) |
| `rendering` | The engine's `PreviewRenderer::render_frame` (decode, compose, convert to YUV) |
| `encoding` | Copying the YUV planes into the answer |
| `roundTrip` | From `invoke` to the bytes in JavaScript |
| `transfer` | `roundTrip` minus the three engine times: Tauri's IPC, both ways |
| `bytes` | The answer's size (12-byte timing header + width, height and the Y, U, V planes) |
| `decode`, `draw` | Reading the bytes in JavaScript, and WebGL's texture upload and draw |
| `interval` | Between two frames shown (playback) |
| `latency` | Scrubbing: from the request to the frame shown |

Playback works in slots of one frame's duration from the first frame shown, with
`framesAhead` requests waiting at the back end. A frame shown after its slot is
**late**; a frame whose slot is over before its turn comes is **skipped** (never
asked for). **Dropped** = skipped + late: a frame is on time only if it arrives
within its own slot, so once playback falls behind every frame counts. The frame
rate reached is the frames shown, late ones included, per second between the first
and the last. Summaries give the median (p50), 95th percentile, maximum and mean.

How a frame travels, since it decides the numbers: Android's web view cannot give
the request's body to Tauri, so `invoke` goes through `postMessage`. An answer of
1 KB or more is not sent back in that message: Tauri stores it, tells the page
through an `eval`, and the page fetches it from Tauri's custom protocol
(`plugin:__TAURI_CHANNEL__|fetch`, served by `shouldInterceptRequest`, which copies
the bytes through the JNI). The `transfer` time is that path.

### First measurements

On the emulator only so far (2026-12-04, desktop PC, Medium Phone API 36 x86_64
started as in "Running the tests on the emulator or a phone": Google's software
H.264 decoder, and the CPU renderer since the emulator's OpenGL ES 3.0 has no
compute shaders), with the script's two test videos, a 411 × 562 CSS px preview
area at 2.625 device pixels per CSS pixel, 150 frames of playback and 30 jumps per
size, three runs. Medians (p50), in milliseconds, as the range over the three runs:

| Video, frame asked | Frame drawn, bytes | Playback fps (of 30) | Engine | Transfer | Round trip | Upload + draw | Scrubbing latency |
|---|---|---|---|---|---|---|---|
| 1080p, full area | 1080 × 606, 0.98 MB | 14–19 | 35–49 | 57–72 | 98–132 | 0.3–0.4 | 550–650 |
| 1080p, half | 540 × 302, 0.24 MB | 18–26 | 29–44 | 41–48 | 72–111 | 0.2 | 548–566 |
| Vertical, full area | 828 × 1474, 1.83 MB | 13–15 | 44–55 | 74–81 | 126–139 | 0.5 | 433–481 |
| Vertical, half | 414 × 738, 0.46 MB | 11–22 | 36–85 | 43–77 | 87–173 | 0.2 | 416–484 |

What they say:

- **The path works**: every frame reached the page and was drawn, upright (the
  vertical video's rotation is applied), with no failure in six reports (1,800
  frames of playback planned, 360 jumps). Playing, pausing, the scrub bar, the
  strip's drag and pinch and the dark theme were checked by touch (DevTools touch
  events and `adb shell input`).
- **Drawing is not the problem**: WebGL's upload and draw take well under a
  millisecond (p95 under 11 ms); reading the bytes in JavaScript takes nothing.
- **Playback misses 30 fps on the emulator**: 11 to 26 frames per second, nearly
  every frame late. A frame's round trip (about 70 to 170 ms) is longer than the two
  frames of 33 ms the player asks ahead, and it splits roughly evenly between the
  engine and the transfer, the transfer taking a little more.
- **The transfer costs as much as the engine**: alone (scrubbing) it takes 10 to
  11 ms for 0.24 MB, 23 to 27 ms for 0.98 MB and 37 to 40 ms for 1.83 MB (about
  40 MB/s for large frames); during playback, with two frames on their way and the
  page busy, it takes two to three times as long. At the preview's full size it
  alone is longer than a 30 fps frame's 33 ms.
- **Scrubbing waits for the decoder**: 420 to 650 ms per jump, nearly all in the
  engine (decoding from the previous keyframe, every 2 s in the test videos, with a
  software decoder). The transfer adds 10 to 40 ms.

For comparison, the same app on Windows (`npm run tauri dev`: a debug build, FFmpeg,
the GPU renderer on an RTX 4060, WebView2) played 30 of 30 fps with no frame
dropped, at the full area and at half: 824 × 462 frames of 0.57 MB, engine 18 ms,
transfer 6.9 ms and round trip 25.5 ms (p50), scrubbing latency 78 ms. So the
harness does report a path that keeps up, and WebView2's IPC carries a frame two to
four times faster per byte than the emulator's web view (0.98 MB took 23 to 27 ms
there).

These are the emulator's numbers, on the PC's processor with a software decoder and
the CPU renderer: they show that the path works and where the time goes, not how a
phone behaves (hardware decoder, GPU renderer, a slower processor). **The phone run
decides**, with the same command: `./scripts/run-android-trial.ps1 -Abi arm64-v8a`.
If the transfer stays the limit there, the next thing to try is frames that do not
cross the web view's IPC as raw pictures (compressed, or drawn natively under the
web view): the half-size frames here cut the transfer by about a third, but not the
engine's time, and did not reliably play faster.

## Speech recognition

The automatic subtitles (`kadr_engine::automatic_subtitles`, whisper.cpp through
`kadr-speech`) are the engine's `speech` feature, on by default and left out of
Android builds for now
([decision 0043](decisions/0043-speech-recognition-is-an-engine-feature.md)).
`whisper-rs-sys` builds whisper.cpp with CMake, and on Android that needs the NDK's
CMake toolchain file (`<NDK>/build/cmake/android.toolchain.cmake`, with
`ANDROID_ABI`, `ANDROID_PLATFORM` and the Ninja generator), `bindgen` pointed at the
NDK's headers, no MSVC `/utf-8` flag when building on Windows, `GGML_NATIVE=OFF`,
and the NDK's `libc++_shared.so` in the APK. The decision record lists the details,
and the measurements to make on a phone (model size, threads, memory).

## What is left

- **The MediaCodec backend on older Android and on phones**: tested on the API 36
  emulator only. Exported sound writes the AAC priming frames at negative times (an
  edit list) from Android 11 on. Android 9 and 10's MP4 writer would **abort the
  whole app** on a negative time (`CHECK_GE` in `MPEG4Writer`, inside the app's
  process), so there the priming frames are left out (decision 0042, "Lessons");
  that path is tested on API 36 with the writer told to refuse negative times, but
  Android 9 and 10 themselves have not run it. Run the tests on an API 28 and an
  API 30 emulator or phone, and on a real phone (hardware codecs, vendor colour
  formats).
- **The GPU renderer on OpenGL ES 3.0** (phones without a usable Vulkan driver): it
  refuses such adapters, so they get the CPU renderer. Asking them for WebGL 2's
  limits (no compute shaders) opened the emulator's OpenGL ES, but every GPU
  comparison then failed (mean Y difference 50 to 95): find out on a real phone
  whether Kadr's shaders or the emulator's translator are at fault before allowing
  it. The GPU comparisons have not run on Android's Vulkan either (see above).
- **Speech recognition on the phone**: whisper.cpp built with the NDK (see
  "Speech recognition" above), then the `speech` feature turned on for Android.
- **The Android app**: the trial (`apps/mobile`, "Tauri app (trial)" above) shows
  preview frames; the editor itself is left: touch timeline, gallery import (the
  system's photo picker), export to the gallery, permissions, sound, a release key.
- **Claude on the phone**: a local MCP server cannot be reached from the phone's
  Claude app. The options will be studied and presented to the owner later.
