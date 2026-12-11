# 0125. Speech recognition on Android: whisper.cpp built with the NDK

- Status: Accepted
- Date: 2026-12-11

## Context

The automatic subtitles (decision 0057) recognise speech on the device with
whisper.cpp, through `kadr-speech` and `whisper-rs` 0.16 (`whisper-rs-sys` 0.15,
whisper.cpp 1.8.3). Decision 0043 left them out of Android builds, because
`whisper-rs-sys` did not build for Android as is, and listed what it would take.
The owner asked for them on the phone (phase 9h).

`whisper-rs-sys` builds whisper.cpp from source with CMake, through the `cmake`
crate, and generates its bindings with `bindgen`. From outside, it can be told
only through environment variables: it forwards every `CMAKE_*`, `GGML_*` and
`WHISPER_*` variable to CMake as a definition. On Android it links the shared C++
runtime (`c++_shared`). Whatever the target, when the computer building runs
Windows it adds MSVC's `/utf-8` flag and links `advapi32`.

What the build has to give whisper.cpp:

- CMake with the NDK's toolchain file and `ANDROID_ABI`, and on Windows the Ninja
  generator (the default Visual Studio generator cannot build for Android);
- no `/utf-8`, which the NDK's clang reads as a file name;
- processor features chosen for phones, never the building computer's
  (`-march=native`, see CLAUDE.md);
- `bindgen` pointed at the NDK's headers;
- the C++ runtime, `libc++_shared.so`, next to the program or in the APK.

The build has to work from the owner's Windows computers, without Windows'
Developer Mode or new tools, and on CI's Linux runners.

## Options considered

1. **Patch `whisper-rs-sys`** (a `[patch.crates-io]` copy in the repository) to
   forward `ANDROID_ABI` and `ANDROID_PLATFORM` and to test the target rather than
   the building computer for `/utf-8` and `advapi32`. This is what decision 0043
   expected: the `cmake` crate treats a build as an NDK build only when it is
   given `ANDROID_ABI` and a toolchain file named exactly
   `android.toolchain.cmake`. But Kadr would carry a fork of a build script, to
   be redone at every `whisper-rs` update.
2. **A toolchain file of Kadr's, named by `CMAKE_TOOLCHAIN_FILE_<target>`.** The
   `cmake` crate reads a target-specific `CMAKE_TOOLCHAIN_FILE_aarch64_linux_android`
   (and `CMAKE_GENERATOR_…`) before the plain variables, so only Android builds see
   it. The file sets what `whisper-rs-sys` cannot pass: the ABI, from the Rust
   target being built (`CARGO_CFG_TARGET_ARCH`, in the build script's
   environment), Android 9, the shared C++ runtime and the processor features;
   it removes `/utf-8` from the flags, then includes the NDK's own toolchain
   file. The `cmake` crate does not recognise it as an NDK build and adds `cc`'s
   own Android flags (`--target=x86_64-linux-android -fPIC …`) in front of the
   NDK's: the same compiler and target, so they agree (the NDK's
   `--target=…28` comes last and wins).
3. **Build whisper.cpp apart** (a script, or a prebuilt library in the repository
   or a CI artifact) and link it. Two builds to keep in step, binary files in the
   repository, and `whisper-rs-sys` would still want to build its own.
4. **Android's own speech recognition** (`SpeechRecognizer`). It is not on every
   phone, often runs on Google's servers, and is not whisper: the subtitles would
   differ from the desktop's and the speech might leave the phone, against Kadr's
   privacy and "no external service" rules.

## Decision

Option 2.

- `crates/kadr-speech/android/whisper.toolchain.cmake` finds the NDK cargo-ndk
  uses (`CARGO_NDK_SYSROOT_PATH`), or `ANDROID_NDK_HOME`, `ANDROID_NDK_ROOT` or
  `NDK_HOME`; maps `aarch64` to `arm64-v8a` and `x86_64` to `x86_64` (the
  emulator), refusing anything else; sets `ANDROID_PLATFORM android-28`
  (decision 0041) and `ANDROID_STL c++_shared`; removes `/utf-8`; and includes
  `<NDK>/build/cmake/android.toolchain.cmake`.
- **Processor features.** Cross-compiling turns `GGML_NATIVE` off, and with it
  every optional instruction set; the toolchain file sets it off explicitly too.
  - `arm64-v8a`: `GGML_CPU_ARM_ARCH=armv8.2-a+dotprod+fp16`. The dot product
    (`sdot`) and half-precision arithmetic are what make whisper.cpp's quantised
    models fast on ARM. Processors with Cortex-A55 and A75 cores or newer have
    them: high and middle range phones since 2018, the owner's included. Some
    low-cost phones sold until about 2022 still have only Cortex-A53 and A73
    cores, which lack them, and would stop at the first such instruction
    (SIGILL): `kadr_speech::missing_processor_features` asks the processor
    (`is_aarch64_feature_detected!`) and `SpeechRecognizer::load` refuses with
    `RecognitionError::ProcessorTooOld` before whisper.cpp runs. ggml's runtime
    choice between several builds (`GGML_CPU_ALL_VARIANTS`, loaded as separate
    libraries) would serve those phones too, at the cost of loading libraries by
    path inside an APK, for processors too slow for whisper anyway.
  - `x86_64` (the emulator): `GGML_SSE42`, the most Android's x86_64 ABI
    guarantees. The emulator runs it slower than the PC could.
- **Ninja on Windows.** `CMAKE_GENERATOR_<target>=Ninja`, with the Android SDK's
  CMake package (`cmake\3.22.1\bin`, which has `ninja.exe`, installed with
  Android Studio) put on the `Path` when no Ninja is there. CI's Linux runners
  have Ninja and use the default generator.
- `scripts/android-speech-build-environment.ps1` sets these variables for a
  PowerShell session (`Set-AndroidSpeechBuildEnvironment`, then
  `Restore-AndroidSpeechBuildEnvironment`); `scripts/run-android-tests.ps1` uses
  it. CI's Android job sets `CMAKE_TOOLCHAIN_FILE_aarch64_linux_android`, builds,
  lints, documents and links `kadr-speech` and the engine with `speech`, and keys
  its build cache on the toolchain file (cargo does not watch it).
- **`bindgen`** works as is: cargo-ndk sets
  `BINDGEN_EXTRA_CLANG_ARGS_<target>` to the NDK's sysroot, and the bindings are
  generated for the target (no fallback to the bundled ones).
- **`advapi32`**: on a Windows computer `whisper-rs-sys` asks to link it even for
  Android, where it does not exist. `kadr-speech`'s build script writes an empty
  static library of that name and adds its folder to the link path, only when
  building for Android on Windows.
- **The C++ runtime**: test programs run from `adb shell` get the NDK's
  `libc++_shared.so` beside them (`LD_LIBRARY_PATH`); the app carries it in its
  APK (`jniLibs/<abi>`), next to its own library.
- **Threads**: `RecognitionSettings::thread_count` lets the caller choose; by
  default Kadr takes the processor's cores, eight at most (the desktop's rule).
  See the measurements below before changing it for phones.
- **Models** stay as on the desktop (decision 0057): `SpeechModelStore` with the
  app's own folder, a model downloaded only after the user agreed
  (`allowModelDownload`). Tests use a model already on the computer, copied to
  the device; nothing downloads one.

## Measurements on the emulator

On the API 36 emulator (x86_64, 4 cores, 2 GB, SSE4.2 build), with the tiny model
(`ggml-tiny-q5_1.bin`, 32 MB), the only one on the computer (downloading others
needs the owner's OK), a minute of English speech took 31 to 32 s on one thread,
17 to 19 s on two and 13 s on four (4.6 to 4.7 times faster than real time), and
the program peaked at 253 MB resident (docs/android.md, "Speed on the emulator").
The engine's automatic subtitles test turned the spoken clip into the expected
cues there, through the MediaCodec backend.

The emulator runs on the PC's processor, shared with the rest of the PC, and
without the dot product path phones use: these numbers check that recognition
works and fits in memory, not how fast a phone is.

## Consequences

- `kadr-engine` builds with `speech` on Android when the environment above is
  set; without it, `whisper-rs-sys`'s CMake fails with Visual Studio errors on
  Windows. Desktop builds do not change: the target-specific variables are read
  only for Android targets.
- A change to the toolchain file needs `cargo clean -p whisper-rs-sys --target
  <triple>` locally; CI's cache key changes with it.
- A `whisper-rs` update must be checked on Android: the variables it forwards,
  the libraries it links, and its CMake options.
- Phones whose cores are all older than ARMv8.2 (Cortex-A53 and A73) cannot use
  automatic subtitles; they get a clear message instead of a crash.
- **To measure on the owner's phone**: the same example (`transcription_speed`,
  docs/android.md, "Speech recognition") with tiny, then base and small if the
  owner agrees to download them (about 60 and 190 MB in their `q5_1` form): time
  per minute of speech for 1, 2, 4 and all cores (big and little cores differ),
  memory, and the battery's warmth over a long video. Then choose the model the
  app offers first on a phone and the default thread count.
