# 0043. Speech recognition is an engine feature, left out of Android builds for now

- Status: Accepted
- Date: 2026-12-04

## Context

Phase 8h added automatic subtitles (decision 0057): `kadr-engine`'s
`automatic_subtitles` module mixes the timeline's sound and hands it to `kadr-speech`,
which runs whisper.cpp through `whisper-rs`. `whisper-rs-sys` builds whisper.cpp from
source with CMake in its build script, and generates its bindings with `bindgen`.

The engine depended on `kadr-speech` unconditionally, so the Android build of the
engine (decision 0040, `--no-default-features`) broke as soon as phase 8 was merged
into phase 9a. Building `whisper-rs-sys` for `aarch64-linux-android` with
`cargo ndk` on Windows fails twice:

- `bindgen` cannot find the C compiler's own headers for Android
  (`'stdbool.h' file not found` in `ggml.h`). The build script then falls back to the
  bindings bundled with the crate, with a warning.
- CMake is run without the NDK's toolchain file, so on Windows it picks the Visual
  Studio generator, which cannot build for Android (`Android-Determine.cmake` and
  MSBuild errors). The build script also passes MSVC's `/utf-8` flag whenever the
  **computer building** runs Windows, which the NDK's clang rejects.

The Android app does not exist yet, and nothing in phase 9a or 9b needs speech
recognition. Making whisper.cpp build for Android is real work (see below), with
choices of its own (which model sizes a phone can run, threads, memory).

## Options considered

1. **A `speech` feature of `kadr-engine`, on by default.** `kadr-speech` becomes an
   optional dependency and `automatic_subtitles` exists only with the feature. Desktop
   builds do not change; Android builds (`--no-default-features`) leave it out, like
   FFmpeg. The crates that use automatic subtitles (`kadr-tools`, `kadr-cli`, the
   desktop app) ask for the feature by name.
2. **Leave `kadr-speech` out on Android with a target-specific dependency.** No flag,
   but the choice is hidden in `Cargo.toml`, a desktop build without whisper.cpp
   becomes impossible, and the day Android gets speech the dependency has to move
   anyway.
3. **Build whisper.cpp for Android now.** Speech recognition on the phone at once, but
   it needs a patched `whisper-rs-sys` on Windows, the NDK's CMake set-up in CI, and
   the C++ runtime shipped in the APK, for a feature no Android interface uses yet.
4. **Move automatic subtitles out of the engine** into their own crate. A clean
   boundary, but interfaces would talk to two crates, against decision 0001 ("the
   engine is the single entry point").

## Decision

Option 1.

- `kadr-engine`: `default = ["ffmpeg", "speech"]`, `speech = ["dep:kadr-speech"]`.
  `kadr_engine::automatic_subtitles` is `#[cfg(feature = "speech")]`; nothing else in
  the engine uses `kadr-speech`.
- `kadr-tools`, `kadr-cli` and `kadr-desktop` depend on `kadr-engine` with
  `features = ["speech"]`, so they keep it even if the workspace one day stops using
  the engine's default features. `kadr-mcp` gets it through `kadr-tools`.
- The engine's integration test `automatic_subtitles` has
  `required-features = ["speech"]`.

## Consequences

- Desktop: same commands, same result. Android: the same commands as before
  (`--no-default-features`) build the engine without whisper.cpp, CMake or `bindgen`.
- Code outside `automatic_subtitles.rs` that names `kadr_speech` or
  `crate::automatic_subtitles` must be `#[cfg(feature = "speech")]`, or the Android
  build breaks; an engine test file using speech needs `required-features`.
- Speech on Android is left for later. It would need:
  - CMake run with the NDK's toolchain: `CMAKE_TOOLCHAIN_FILE` set to
    `<NDK>/build/cmake/android.toolchain.cmake`, with `ANDROID_ABI` (`arm64-v8a`),
    `ANDROID_PLATFORM` (`android-28`) and the Ninja generator (`CMAKE_GENERATOR`).
    `whisper-rs-sys` passes every `CMAKE_*`, `GGML_*` and `WHISPER_*` environment
    variable on to CMake as a `Config::define`, but not `ANDROID_*` ones. The
    `cmake` crate (0.1.58, `Config::uses_android_ndk`) treats a build as an NDK
    build, leaving the compiler flags to the toolchain file, only when both are
    given through `Config::define`: `ANDROID_ABI`, and a `CMAKE_TOOLCHAIN_FILE`
    whose file name is exactly `android.toolchain.cmake`. Otherwise it passes
    `cc`'s own Android flags in `CMAKE_C_FLAGS` / `CMAKE_CXX_FLAGS` next to the
    toolchain file's. So `whisper-rs-sys` must be patched to forward `ANDROID_ABI`
    (and `ANDROID_PLATFORM`) as defines, with `CMAKE_TOOLCHAIN_FILE` pointing at
    the NDK's own file. A wrapper toolchain file does **not** work: the crate
    cannot see an `ANDROID_ABI` set inside CMake, and the wrapper has another name.
  - On a Windows computer, `whisper-rs-sys` without its `/utf-8` flag (it tests the
    computer building, not the target): a patch, or Android builds made on Linux or
    macOS only (CI).
  - `bindgen` given the NDK's sysroot and clang's headers
    (`BINDGEN_EXTRA_CLANG_ARGS_aarch64_linux_android`), or the bundled bindings
    (`WHISPER_DONT_GENERATE_BINDINGS`) once checked against the vendored whisper.cpp.
  - `GGML_NATIVE=OFF` and the phone's processor features chosen explicitly (ARMv8.2
    dot product…), as on CI (CLAUDE.md, "whisper.cpp is built with `-march=native`").
  - The NDK's `libc++_shared.so` in the APK: `whisper-rs-sys` links the shared C++
    runtime on Android.
  - Measurements on a phone: which models (tiny, base, small) transcribe fast enough,
    with how many threads, in how much memory.
