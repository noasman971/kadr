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
| `kadr-media` | The FFmpeg backend is left out (`ffmpeg` feature off). The MediaCodec backend arrives in phase 9b |
| `kadr-engine` | Builds without FFmpeg and without speech recognition (`--no-default-features`); `create_platform_media_backend()` picks the backend. The rest builds as is (export, preview, proxies, blur tracking, stabilisation, silence removal, subtitle files): it reads and writes media only through the `MediaBackend` traits |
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
cargo ndk --target arm64-v8a --platform 28 build -p kadr-core -p kadr-vision -p kadr-render -p kadr-engine --no-default-features --lib
```

- `--target arm64-v8a`: phones. Use `x86_64` for the emulator.
- `--platform 28`: the minimum API level (decision 0041).
- `--no-default-features`: leaves out FFmpeg and speech recognition (the engine's
  `ffmpeg` and `speech` features). **Forgetting it fails inside a build script**
  (`ffmpeg-sys-next`'s or `whisper-rs-sys`'s), with an error about FFmpeg,
  `libclang`, `stdbool.h` or CMake that does not mention Android.
- `--lib`: the engine's tests decode and encode real files with FFmpeg on the
  development machine, so they are not built for Android.

Lint and link the test programs (linking checks that every system library the code
needs exists on Android):

```powershell
cargo ndk --target arm64-v8a --platform 28 clippy -p kadr-core -p kadr-vision -p kadr-render -p kadr-engine --no-default-features --lib -- -D warnings
```

```powershell
cargo ndk --target arm64-v8a --platform 28 test --no-run -p kadr-core -p kadr-vision -p kadr-render
```

CI runs the same three commands in the job "Android build (aarch64-linux-android)",
with the NDK preinstalled on GitHub's Linux runners. The job is **not a required
check** of `main` yet.

The engine's own tests decode real files with FFmpeg, so they run on the development
machine. To check that the engine, its tests and its documentation still build
without the default features, as Android builds it (CI's Linux "Build, lint, test and
docs" job does it too):

```powershell
cargo clippy -p kadr-engine --no-default-features --all-targets -- -D warnings
cargo test -p kadr-engine --no-default-features --lib
cargo doc -p kadr-engine -p kadr-media --no-deps --no-default-features
```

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

- **MediaCodec backend** (phase 9b): probing, hardware decoding and encoding, sound,
  behind the same `MediaBackend` traits as FFmpeg.
- **Running the tests on a phone or the emulator** (phase 9b): the test programs build
  and link, but nothing runs them on Android yet.
- **Speech recognition on the phone**: whisper.cpp built with the NDK (see
  "Speech recognition" above), then the `speech` feature turned on for Android.
- **The Android app** (phase 9, after phase 6): Tauri 2, touch timeline, gallery
  import, export to the gallery, permissions. Built as a `cdylib` loaded by the app.
- **Claude on the phone**: a local MCP server cannot be reached from the phone's
  Claude app. The options will be studied and presented to the owner later.
