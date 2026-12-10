# Android

Kadr's engine is written once and runs on desktop and on Android phones. This page
explains how to build the engine for Android, what works there today and what is
left. The Android **app** (Tauri 2, touch interface) comes later in phase 9, after
the desktop app of phase 6.

## What runs on Android

| Crate | On Android |
|---|---|
| `kadr-core` | Builds and runs as is: no platform code |
| `kadr-vision` | Builds and runs as is: plain Rust arithmetic |
| `kadr-render` | `wgpu` picks Vulkan, or OpenGL ES when the phone has no usable Vulkan driver; the CPU renderer is the fallback |
| `kadr-media` | The MediaCodec backend (`mediacodec` feature, [decision 0042](decisions/0042-mediacodec-through-the-ndk.md)) instead of FFmpeg: probing, hardware decoding, sound at any speed, H.264 and AAC export, still pictures. Its tests run on the emulator (see "Running the tests on the emulator or a phone") |
| `kadr-engine` | Builds without FFmpeg and without speech recognition, with the `mediacodec` feature (`--no-default-features --features mediacodec`); `create_platform_media_backend()` then gives the MediaCodec backend. The rest builds as is (export, preview, proxies, blur tracking, stabilisation, silence removal, subtitle files): it reads and writes media only through the `MediaBackend` traits. Its tests run on the emulator with the MediaCodec backend ([decision 0045](decisions/0045-engine-tests-run-on-the-platforms-backend.md)), except proxies (the MediaCodec backend makes none yet) and speech |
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
- `--lib`: the library only. The test programs are built by the commands below.

Lint, document and link the test programs (linking checks that every system library
the code needs exists on Android):

```powershell
cargo ndk --target arm64-v8a --platform 28 clippy -p kadr-core -p kadr-vision -p kadr-render -p kadr-media -p kadr-engine --no-default-features --features kadr-engine/mediacodec --lib -- -D warnings
cargo ndk --target arm64-v8a --platform 28 clippy -p kadr-media -p kadr-engine --no-default-features --features kadr-engine/mediacodec --all-targets -- -D warnings
cargo ndk --target arm64-v8a --platform 28 doc -p kadr-media -p kadr-engine --no-default-features --features kadr-engine/mediacodec --no-deps
cargo ndk --target arm64-v8a --platform 28 test --no-run -p kadr-core -p kadr-vision -p kadr-render -p kadr-media -p kadr-engine --no-default-features --features kadr-engine/mediacodec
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

The engine's tests read and write files with the platform's backend
(`crates/kadr-engine/tests/support/mod.rs`,
[decision 0045](decisions/0045-engine-tests-run-on-the-platforms-backend.md)): FFmpeg
on the development machine, whatever features the engine is built with, and
MediaCodec on Android. To check that the engine, its tests and its documentation
still build without the default features (CI's Linux "Build, lint, test and docs"
job does it too):

```powershell
cargo clippy -p kadr-engine --no-default-features --all-targets -- -D warnings
cargo test -p kadr-engine --no-default-features --lib
cargo doc -p kadr-engine -p kadr-media --no-deps --no-default-features
```

## Running the tests on the emulator or a phone

Rust test programs are ordinary command-line programs: built for Android, they run
in `adb shell` with the device's real codecs and GPU drivers.
`scripts/run-android-tests.ps1` builds the test programs of `kadr-core`,
`kadr-vision`, `kadr-render`, `kadr-media` and `kadr-engine` (MediaCodec backend),
copies them to `/data/local/tmp/kadr-tests`, runs them one at a time and deletes
them. The engine's tests write their videos on the device with its own encoders
(barcodes, beeps, synthetic scenes with a known object or camera shake), then
export, track, stabilise and preview them there, and read the results back:
nothing is copied from the computer for them. With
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
- **The Android app** (phase 9, after phase 6): Tauri 2, touch timeline, gallery
  import, export to the gallery, permissions. Built as a `cdylib` loaded by the app.
- **Claude on the phone**: a local MCP server cannot be reached from the phone's
  Claude app. The options will be studied and presented to the owner later.
