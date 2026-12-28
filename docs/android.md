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
| `kadr-media` | The MediaCodec backend (`mediacodec` feature, [decision 0042](decisions/0042-mediacodec-through-the-ndk.md)) instead of FFmpeg: probing, hardware decoding (HDR videos become SDR, and Android's software decoder reads what the phone's refuses, [decision 0072](decisions/0072-hdr-videos-become-sdr-at-the-decoder.md), "Colours, and the log line of each video" below), proxies (decision 0046), sound at any speed, H.264 or HEVC and AAC export (phase 8n: the phone's HEVC encoder, then `c2.android.hevc.encoder` from Android 10; which encoders start is measured once), the sound alone as M4A, WAV or MP3 (Android has no MP3 encoder: LAME is compiled into Kadr, [decision 0126](decisions/0126-mp3-with-lame-compiled-into-kadr-on-android.md)), still pictures. Its tests run on the emulator (see "Running the tests on the emulator or a phone") |
| `kadr-engine` | Builds without FFmpeg, with the `mediacodec` feature (`--no-default-features --features mediacodec`), and with speech recognition when the `speech` feature is asked for (see "Speech recognition" below); `create_platform_media_backend()` then gives the MediaCodec backend. The rest builds as is (export, animated GIFs and still pictures, which the engine writes in Rust (decisions 0101, 0102), preview, proxies, blur tracking, stabilisation, silence removal, subtitle files): it reads and writes media only through the `MediaBackend` traits. Its tests run on the emulator with the MediaCodec backend ([decision 0045](decisions/0045-engine-tests-run-on-the-platforms-backend.md)), proxies and automatic subtitles included. The MediaCodec backend makes proxies too: small videos whose every frame is a keyframe, for quick jumps ([decision 0046](decisions/0046-all-keyframe-proxies-on-android.md), "Proxies" below) |
| `kadr-speech` | whisper.cpp built with the NDK through a CMake toolchain file of Kadr's ([decision 0125](decisions/0125-whisper-cpp-built-for-android-with-the-ndk.md), "Speech recognition" below); its tests run on the emulator with a model copied from the computer |
| `kadr-cli`, `kadr-mcp`, `kadr-tools` | Desktop only |

The oldest supported Android is **Android 9 (API level 28)**; see
[decision 0041](decisions/0041-minimum-android-api-level.md). Media backend features:
[decision 0040](decisions/0040-media-backend-features.md). Speech recognition feature:
[decision 0043](decisions/0043-speech-recognition-is-an-engine-feature.md), and on
Android [decision 0125](decisions/0125-whisper-cpp-built-for-android-with-the-ndk.md).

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

With speech recognition (the automatic subtitles), whisper.cpp's CMake build needs
Kadr's toolchain file and, on Windows, the Ninja generator (see "Speech
recognition" below). Dot-source the helper script, which sets the variables in
this PowerShell session, then add `-p kadr-speech` and the engine's `speech`
feature to any of the commands in this section:

```powershell
. .\scripts\android-speech-build-environment.ps1
$saved = Set-AndroidSpeechBuildEnvironment
cargo ndk --target arm64-v8a --platform 28 build -p kadr-media -p kadr-speech -p kadr-engine --no-default-features --features kadr-engine/mediacodec,kadr-engine/speech --lib
Restore-AndroidSpeechBuildEnvironment $saved
```

The first build of whisper.cpp takes about five minutes per target.

Lint, document and link the test programs (linking checks that every system library
the code needs exists on Android):

```powershell
cargo ndk --target arm64-v8a --platform 28 clippy -p kadr-core -p kadr-vision -p kadr-render -p kadr-media -p kadr-engine --no-default-features --features kadr-engine/mediacodec --lib -- -D warnings
cargo ndk --target arm64-v8a --platform 28 clippy -p kadr-media -p kadr-engine --no-default-features --features kadr-engine/mediacodec --all-targets -- -D warnings
cargo ndk --target arm64-v8a --platform 28 doc -p kadr-media -p kadr-engine --no-default-features --features kadr-engine/mediacodec --no-deps
cargo ndk --target arm64-v8a --platform 28 test --no-run -p kadr-core -p kadr-vision -p kadr-render -p kadr-media -p kadr-engine --no-default-features --features kadr-engine/mediacodec
```

The MediaCodec backend's arithmetic (picture layouts, colour entries, resampling,
time stretch, frame rates, rotations, AAC frame times) compiles on the development
machine too, so its tests run without a phone:

```powershell
cargo test -p kadr-media --no-default-features --features mediacodec --lib
```

CI runs all of these in the job "Android build (aarch64-linux-android)", with the NDK
preinstalled on GitHub's Linux runners; its build and lint steps take the mobile app's
back end too (`-p kadr-mobile`, see "Tauri app (trial)"), whose Android-only code
builds nowhere else. Without Tauri's CLI it builds in development mode, which needs no
built front end. The job builds the test programs but does not run them: an emulator
would take minutes to boot on every run and would test Google's software codecs
rather than a phone's. The job is **not a required check** of `main` yet.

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
`kadr-vision`, `kadr-render`, `kadr-media`, `kadr-speech` and `kadr-engine`
(MediaCodec backend, with speech recognition), copies each to `/data/local/tmp/kadr-tests` just before running it and deletes it
afterwards: a debug engine test program is about 250 MB, and all of them no longer
fit in an emulator's data partition (5.8 GB, most of it the system's). The engine's tests write their videos on the device with its own encoders
(barcodes, beeps, synthetic scenes with a known object or camera shake), then
export, track, stabilise and preview them there, and read the results back:
nothing is copied from the computer for them. With
`kadr-media`, it also writes a video with the desktop backend (B-frames, AAC encoder
delay) and checks that the phone reads it exactly: this needs FFmpeg set up for the
desktop build. Without it the script stops; `-WithoutDesktopMadeVideo` runs the
other tests and skips that one. The script sets `KADR_REQUIRE_DESKTOP_MADE_VIDEO` on
the device, so the test fails rather than skipping if the video does not reach it.

With `kadr-speech` or `kadr-engine`, the script builds whisper.cpp (see "Speech
recognition" below) and also copies to the device the NDK's `libc++_shared.so`
(whisper.cpp links the shared C++ runtime; the programs find it through
`LD_LIBRARY_PATH`), a speech model already on the computer and the spoken clip
`tests/fixtures/speech/jfk.ogg`. It sets `KADR_REQUIRE_SPEECH_MODEL=1` there, so
the speech tests fail rather than skip if the model does not reach them. The
model is `-SpeechModel <file>`, `KADR_SPEECH_TEST_MODEL`, or `ggml-tiny-q5_1.bin`
in `%LOCALAPPDATA%\Kadr\speech-models`. The script **never downloads a model**:
without one it stops, and `-WithoutSpeechModel` runs the other tests.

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
   ./scripts/run-android-tests.ps1 -Packages kadr-engine -KeepExportsIn exports-from-the-phone
   ```

   `-Serial` is needed when several devices are connected. `-TestArguments` is one
   string, split on spaces on the device (`powershell -File` cannot pass an array).
   The fourth line measures 1080p encoding and decoding speed. The last one brings
   back the files some engine tests export on the device (a cut edit with music
   and a speed change, a tracked blur, the tracking debug video, a phone video
   turned upright), to check them on the computer with FFmpeg, a decoder
   independent of the phone's: `ffprobe -count_frames -show_streams`, and a frame
   with `ffmpeg -i tracked_blur.mp4 -vf "select='eq(n\,37)'" -frames:v 1 frame.png`.

   The script copies every test program before running any. Debug programs are
   large: on 2026-12-10, `kadr-engine`'s alone no longer fitted in the 1.7 GB an
   emulator started with `-read-only` had free ("remote write failed: No space
   left on device"; the programs not copied are reported as failed). Run one
   package at a time, and push what is left one program at a time
   (`adb push`, then `TMPDIR=<folder> ./<program> --test-threads=1` in
   `adb shell`, then delete it), or use `-Release`.
   The tests keep them when `KADR_KEEP_TEST_EXPORTS` names a folder, on the
   computer too.
3. **Stop the emulator** you started, and only that one:
   `adb -s emulator-5560 emu kill`.

On the emulator (Medium Phone, API 36, x86_64, Windows host) every test passes, the
GPU comparisons skipped as said above; the 1080p measurement gave 106 frames per second encoding (`c2.android.avc.encoder`,
software) and 153 decoding and converting to Kadr's YUV pictures. A phone's hardware
codecs will differ: measure there before relying on these numbers. Nothing has been
run on API 28 to 30 yet (see "What is left").

The engine's tests passed there on 2026-12-10, 144 tests in 12 programs (about
four minutes, stabilisation the longest): exports with cuts, a speed change and
music, text, subtitles, transitions, colour effects and LUTs; the tracked blur's
analysis, correction, debug video and blurred export; stabilisation; silence
removal; the preview, thumbnails and waveforms; a phone video's rotation. Their
exports, checked on the computer with FFmpeg 9.1:

- the cut edit: 150 pictures, exactly 5.000 s, the sound starting at 0 (the AAC
  priming in an edit list) and ending 8 ms before the pictures (its partial last
  frame left out); the beeps at 1.000 and 4.000 s exactly, and 9 to 15 ms late in
  the 1.5 × stretch, where the desktop's `atempo` also shifts up to 15 ms;
- the phone video: stored 192 × 320 with no rotation tag, the face in the
  top-right corner as the phone held it;
- the tracked blur: an elliptical blur over the moving object at frames 5, 37
  and 70, the background sharp;
- every file decodes without an error.

Running them found two MediaCodec bugs that `kadr-media`'s round trip missed
(decision 0042, "Lessons"): a decoder flushed before its first output lost its
set-up, so every read not starting at the video's first frame failed, and
exports outlasted their pictures by up to one AAC frame.

`cargo-ndk` reads cargo's messages itself and prints no test program paths; the
script asks cargo again in `cargo ndk-env`'s environment. The snapshot test of
`kadr-core` (`insta`) compares with files in the source folder, which are not on the
device: its assertion is left out on Android, the rest of the test runs.

## Proxies

A compressed video can only be entered at a keyframe, and phones and cameras put
them one or two seconds apart: a jump decodes everything from the keyframe before
the frame asked for, up to 60 frames. On the owner's phone a jump took 191 to 214 ms
in the engine (median), 355 to 374 ms at p95, against the trial's 150 ms scrubbing
limit. As on the computer (decision 0055), the preview reads a **proxy** instead:
on a phone, a small video with a keyframe every 8 frames
([decision 0046](decisions/0046-all-keyframe-proxies-on-android.md), changed by
[decision 0074](decisions/0074-a-phones-gpu-reads-large-videos.md)).

- **Which videos, what format**: `ProxyFormat::PHONE` (`kadr_engine::proxies`),
  which `ProxyFormat::for_this_platform()` and `ProxyCache::new` pick on Android.
  Every opaque video gets a proxy (`ProxyRule::EveryVideo`, reason `SlowToJump`;
  never one that may be transparent), at most 1280 × 720 either way round, a
  keyframe every 8 frames. Each proxy's description (`<key>.json`) records the format it
  was made in, so a cache never uses a computer's proxy on a phone or the other way
  round.
- **How it is made**: `MediaBackend::make_video_proxy` in the MediaCodec backend
  (`kadr-media/src/mediacodec/video_proxy.rs`). The original is decoded in order by
  MediaCodec, each picture shrunk by the GPU ("Reading with the GPU", below) or, where
  it cannot, on the CPU by Kadr's box filter
  (`kadr_media::picture_shrinking`: Android has no swscale), encoded by the phone's
  H.264 encoder (Baseline profile, 0.3 bits per pixel, about 8 Mbit/s at
  720p30; Android's software encoders if it refuses) and written by Android's MP4
  writer, at the original's frame times and with its colour matrix and range. No
  sound. About 60 MB per minute.
- **How it is read**: `open_video_proxy` gives a MediaCodec source that jumps to
  the frame asked for unless it is at most 100 ms ahead.
- **What reads it**: as on the computer, only the preview's frame composer and the
  thumbnail maker (`ReadyProxies`); never the export, Claude's pictures or the blur
  analysis. Nothing about proxies goes into `.kadr` files.
- **The app** (`apps/mobile/src-tauri/src/proxy_maker.rs`): opening a project, or
  a video on the *Measure* screen, finds each video's proxy in the app's `Proxies`
  folder or makes it, on a thread of its own, one after the other
  ([decision 0146](decisions/0146-several-videos-and-a-quick-opening.md)): in
  timeline order, the video under the playhead first, and more slowly while the
  preview is asked for frames. Its pictures are worked on by two threads of its own
  (three from eight cores), so the preview does not wait behind them. A video or GIF
  export stops the proxy being made and starts it again afterwards: the phone's codecs
  are the export's meanwhile. The *Measure* screen's top bar shows
  `proxy 40 %`, then `proxy 1280×720`, and the preview reads it from then on. The folder
  keeps at most 2 GB, the least recently used deleted first and the open project's never,
  and always leaves 1 GB free on the phone: other projects' proxies are deleted to make
  room, unless all of them would not be enough. The preview lists only the open
  project's proxies. Proxies made by an older version of Kadr
  (`PROXY_FORMAT_VERSION`) are deleted once, when the app first needs one.
  A measurement waits until the proxy is made (`Making the proxy… 40 %`), then reads
  it, or the original with `"proxies": "off"`.

**Measuring the engine alone**, without the app: the `preview_frame_times` example
times decoding, playback and scrubbing from the original, then makes the proxy and
times them again from it, with the platform's backend and proxy format. On the
emulator (x86_64; `aarch64-linux-android` and `arm64-v8a` for a phone):

```powershell
cargo ndk --target x86_64 --platform 28 build --release -p kadr-engine --no-default-features --features kadr-engine/mediacodec --example preview_frame_times
adb -s emulator-5560 push <target folder>\x86_64-linux-android\release\examples\preview_frame_times /data/local/tmp/
adb -s emulator-5560 push trial-1080p30.mp4 /data/local/tmp/
adb -s emulator-5560 shell "cd /data/local/tmp && chmod +x preview_frame_times && ./preview_frame_times trial-1080p30.mp4 --size 1080x1236"
```

`--size` is the preview's size in device pixels (the trial's preview area on a
1080 × 2400 screen); the proxy is made in a temporary folder and deleted at the end.

**Before a video has its proxy** (decision record
[0073](decisions/0073-a-phone-reads-large-videos-small.md)), the preview reads the
original at the proxy's size, and thumbnails at 960 pixels: `video_source.rs` averages the
rows straight from the decoder's memory. Proxies are encoded on a thread of their own
(`kadr-proxy-write`), and one that fails is tried twice more. The preview closes its files
after five seconds without a frame asked for, the thumbnails after one: a phone has few
decoders. When one is lost in the middle of a video, `adb logcat -s Kadr` says so ("failed
after giving pictures", with the reason and the wait before the next try).

## Reading with the GPU

Pictures asked smaller than the video (preview, thumbnails, proxies) never pass through
the processor's memory at full size
([decision 0074](decisions/0074-a-phones-gpu-reads-large-videos.md)): the decoder shows
them to the GPU, which shrinks them, turns them upright and converts HDR to SDR
(`kadr-media/src/mediacodec/gpu_reading/`). On the owner's phone, a 4K HDR video at 60
frames per second is read at 106 to 130 frames per second this way, and at 37 without.

- It needs `GL_EXT_YUV_target`. Without it, or after a failure, the processor reads the
  pictures as before; the log line of the video says which one does.
- **The emulator has no such extension**: check a change there on a real phone. The test
  `the_gpu_gives_the_pictures_the_processor_does` compares both ways, and says so when it
  is skipped.
- `KADR_GPU_READING=off` turns it off, for a program started from `adb shell`.
- The `proxy_speed` example of `kadr-engine` measures reading, jumps and proxies on a
  phone, and writes a few of the pictures as PNG files.
- While videos have no proxy, a jump of a second or more shows the keyframe before the
  moment first, then the exact frame (`quick=1` in the frame protocol). The editor says
  *Preparing 42%* only where the GPU cannot read the videos.

## Colours, and the log line of each video

Videos filmed in HDR (HLG or PQ, BT.2020 colours, 10 bits) become ordinary BT.709 ones as
they are decoded ([decision 0072](decisions/0072-hdr-videos-become-sdr-at-the-decoder.md)).
What a phone's decoder does with them differs from one to the next, and a wrong guess
looks like a filter over the picture. So Kadr writes one line per video or proxy it opens,
in the phone's log (`MediaBackend::report_opened_videos_to`), never with a file's name:

```powershell
adb logcat -s Kadr
```

```text
video opened: video/hevc, profile 2, 3840x2160, standard 6, range 2, transfer 7;
  decoder c2.qti.hevc.decoder, asked for 10 bits, read with 10 bits;
  pictures: color-format 54, android._color-format -, image-data yes, standard 6, range 2, transfer 7;
  converted to SDR from Hlg, matrix Bt2020, primaries Bt2020, Limited
```

(One line in the log.) The first part is what the file says, `pictures` what the decoder
gives, and the end what Kadr made of it: `shown as Bt709, Limited` for an ordinary video.

| Number | Meaning |
|---|---|
| standard | 1 = BT.709, 2 and 4 = BT.601, 6 = BT.2020 |
| range | 1 = full, 2 = limited |
| transfer | 3 = SDR, 6 = PQ (HDR10), 7 = HLG |

`(10 bits given up: …)` says why the decoder was asked for 8 bits instead, and `(the
phone's decoder given up: …)` why **Android's software decoder** reads the video
(`mediacodec/software_decoding.rs`): the phone's could not start, or started and gave no
picture. The second case is remembered for the videos of the same codec, profile and size
until Kadr closes. A decoder that does not start is asked for again for about a second
first, since it may only be busy (`codec_waiting.rs`).

Checked in the app on the API 36 emulator (2026-12-22), with an HLG chart in VP9 10-bit
beside its SDR original: a skin of 194, 148, 129 is shown as 180, 141, 122, a grey of 128
as 120, and white, 255, as 224. **The emulator has no HEVC decoder that reads 10 bits**
(`c2.goldfish.hevc.decoder` and `c2.android.hevc.decoder` both refuse): use VP9 profile 2
there, and a phone for HEVC HDR videos.

## How long an export takes, and the log line of each file

Every video Kadr writes on the phone, export or proxy, gets one line in the same log
(`mediacodec/writing_report.rs`, decision record 0127), without the file's name:

```text
export written: 1920x1080 by c2.qti.avc.encoder, 900 pictures in 21.40 s (42.1 a second);
  until each picture came 14.90 s, encoding them 5.20 s;
  until the sound came 0.60 s, encoding it 0.50 s; finishing 0.20 s
```

(One line in the log; these figures are an example, not a measurement.) The file being
written is what says where the time goes: **until each picture came** is the time spent
reading and drawing them, **until the sound came** the time spent mixing it, and
**encoding** counts the wait for the phone's encoder. The largest one is what a quicker
export must work on. When the pictures are drawn on another thread than the one that
writes, the first figure is only what that thread was waited for.

## Export without re-encoding

An export may copy the pictures of a video that nothing changes, as they are compressed in
its file, and encode only the others (decision record 0160). The rules are those of
`kadr_media::compressed_video`, shared with the computer; Android has its own reading and
writing:

- **Reading** (`mediacodec/compressed_source.rs`): `MediaExtractor` gives the pictures as
  they are compressed. Only MP4 and MOV files whose header lists every picture and has a
  single description of them are taken: Android does not say so, so Kadr looks at the
  file's boxes itself (`mp4_boxes.rs`). The colours are judged from what the stream says,
  then the track. A small video that says nothing (up to 720 pixels) is refused: its
  decoder may take it to be BT.601.
- **Picture times** are the first moment the decoded picture is shown at
  (`first_moment_on_screen`): the frame's exact place at the video's rate when Android's
  time, in whole microseconds, is within a microsecond of it.
- **Writing** (`mediacodec/joined_sink.rs`): each stretch of encoded pictures gets a phone
  encoder of its own, whose settings go beside those of the copied videos in the one video
  track. No encoder is started when every picture is copied.
- **The file** is written by Kadr's own MP4 writer, in Rust (`src/mp4_writer/`), and not by
  `AMediaMuxer`, which refuses settings of several profiles in a track, takes no decoding
  times, and aborts the app on a time before zero on Android 9 and 10. Its header
  (`moov`) comes after the pictures and the sound: a program that receives the file little
  by little cannot play it before the end, any other can. Samples go to the file every
  half second; only their sizes and times stay in memory.

The log line of such a file counts the pictures copied:

```text
export written: 1920x1080 by copy, 900 pictures in 1.10 s (818.2 a second); …;
  900 pictures copied; finishing 0.05 s
```

(An example, not a measurement.) `tests/joined_export.rs` of `kadr-media` runs on the
computer and on Android: copied and encoded pictures follow each other, each checked by the
number it shows. The writer's own tests run on the computer, where FFmpeg reads its files.

## Mobile editor

`apps/mobile` is the mobile editor. Its first slice
([decision 0047](decisions/0047-mobile-editor-first-slice.md)) grew out of the
trial below, which stays as its *Measure* screen; its look and layout are those of
decisions [0145](decisions/0145-mobile-dark-design.md) and
[0147](decisions/0147-mobile-placing-live-edits-and-calmer-editor.md).

The app starts on the **projects**, the last saved first, as large covers (the
start of each one's first clip) with their name and when they were saved. *New
project* opens the system's **photo picker** at once: several videos and photos can
be chosen ([decision 0146](decisions/0146-several-videos-and-a-quick-opening.md)),
copied into the app's folder with no permission needed ([decision
0048](decisions/0048-phone-videos-copied-into-the-app-folder.md)), and they go one
after the other in the order they were tapped. The project takes the first video's
size and frame rate (a phone's vertical video gives a vertical project); photos
alone give a 1080p project, upright or lying like the first one. The editor is
shown as soon as the picker closes, with a thin line that fills up as the files are
copied; a file that cannot be read is left out, and the editor says how many were.
*More*, at the top, lists the videos already in the app's `Media` folder, each of
which starts a project, and opens *Measure*; on a computer, which has no photo
picker, *New project* opens it too.

The **editor** shows, from top to bottom:

- a cross back to the projects, the project's size ("1080p") and *Export*, the last
  two opening the export sheet;
- the **preview**, drawn like the trial's (the frame protocol, the desktop's WebGL
  renderer, two frames ahead while playing, the videos' proxies once made). What the
  editor has to say ("Undone: …", or a failure, which stays until it is closed)
  floats over its bottom, so nothing moves when it comes and goes;
- the **transport row**: full screen, the playhead's time and the project's length,
  play / pause, the diamond that keys the selection (phase 9r, below), undo and redo.
  **Full screen** leaves the preview, a slider to move through the project, the time
  and play / pause;
- the **touch timeline**: the main track's clips under a playhead fixed in the
  middle. One finger slides the timeline (the preview follows), two pinch to zoom,
  a tap selects a clip. The selected clip has a white frame, its length in its
  corner and a handle outside each edge: dragging one shows the new edge's frame,
  and letting go **trims** it, the rest of the track following (`rippleTrimClip`).
  Each clip is tiled with **thumbnails** of the moments of its file it shows
  (decision 0049: `get_thumbnail`, the desktop's thumbnail thread), read from the
  proxy once made and, before that, from the keyframe before each moment (decision
  0146). Above it, each **subtitle track** is a lane of cues, the top track first
  (phase 9i, below), above them each track of **overlays** a lane of small filmstrips
  (decision 0157, below), and at the top each **title track** a lane of titles (phase 9l,
  below); under it, each **audio track** is a lane of sounds with their waveforms
  (phase 9k, below);
- a row of **tools that follow the selection** ([decision
  0140](decisions/0140-mobile-blur-and-contextual-tools.md), `ToolRow.svelte`),
  which the thumb scrolls when it outgrows the screen. With something selected, it
  starts with a way back to the whole project's tools.

| Selected | Tools |
|---|---|
| Nothing | *Split* at the playhead, *Music*, *Overlay*, *Text*, *Subtitles*; *Blur*, *Colour* and *Look* for the main track's clip under the playhead, which they select; *Format* |
| A clip of the main track | *Split*, *Speed*, *Sound*, *Delete* (the gap closes: `removeClips` with `closeGaps`), *Blur*, *Colour*, *Look*, *Frame*, *Background*, *Transition*, *Duplicate*, *Replace*, *Freeze frame*, *Mirror*, *Key*, *Blend*, *Steady*, without those the clip cannot take, and *Move on top* when it is not alone on the track |
| An overlay | *Split*, *Sound*, *Speed*, *Colour*, *Look*, *Frame*, *Key*, *Blend*, *More* (the clip's menu), *Move to the video*, *Delete*, without those it cannot take |
| A sound | *Split*, *Sound*, *Speed*, *End with the video* (off when it does not go on after the last picture), *Delete* |
| A title | *Words*, *Style* and *Animation*, which open the one text sheet on its words, its *Style* tab or its *Animations* tab; *Split*, *Delete* |
| A subtitle cue | *Change the words*, *Style*, *Split*, *Delete* |

*Curve* joins them while the playhead is between two keyframes of a clip, a title or
a sound.

**Placing on the preview** (decision 0147, `PlaceOverlay.svelte`): the selected
title or clip has a box on the preview. **One finger moves it, two pinch and turn
it**, and letting go sends the change as one undo step (`setClipValues`, a keyframe
at the playhead for an animated value). A title's box has a button at each corner:
delete, change the words, duplicate, and a handle that turns and resizes it around
its middle with one finger. Around a small title they stand further apart
(`gestures/cornerButtons.ts`), so that a finger on its middle still moves it. What moves lands on the middle of the picture, on its
edges, or in line with the middle and the edges of the other titles and clips shown
at that moment, when it comes less than 7 CSS pixels from them: a yellow line shows
it and the phone clicks (`$desktop/preview/alignmentGuides.ts`, which the
computer's preview shares); it then stays there until the
finger is 13 CSS pixels away (decision 0148). Its edges count only while
it is upright, or a quarter turn, and one finger moves it. It also lands on quarter
turns (within 5°) and, when resized, on its own size (within 3 %). A tap selects
what is under it, the top one first; on the selected title it opens its words, and
beside everything it lets the selection go. A title can still be placed while the
text sheet is open on it.

**Edits shown under the finger** (decision 0147): while a finger places something, or
moves a slider of the picture, blur, title style or subtitle style sheets, and while a
title's words are typed, the preview shows the edit before it is made.
`editorSession.tryOut` runs the tool's change, keeps the edit it would send, and asks
the playhead's frame with it (the frame protocol's `trial`, "How a frame travels"
below); the back end renders a copy of the project after that edit
(`kadr_app_backend::trial_edit`) and changes nothing else: no undo step, no save. The
change is made once, when the finger lifts. While playing, nothing is tried out. The
other sliders (sound, speed, the durations of transitions and of a title's animations)
are sent when the finger lifts, without a trial; a transition or an animation then
plays once.

**Sliders** (`gestures/sliderGesture.ts`): the browser's own takes the value under the
finger as soon as it touches, so scrolling a sheet changed what the finger landed on.
Kadr's moves once the finger has gone 6 CSS pixels, more sideways than up or down, or on
a tap; a scroll that takes the touch over puts the value back. It ticks at each step
when steps are at least 16 CSS pixels apart, otherwise only at the value that changes
nothing. A value let go stays shown until the change is made, and a correction made
meanwhile waits its turn (`gestures/sliderValue.svelte.ts`).

**Sheets and the preview** (`BottomSheet.svelte`, `state/sheetSpace.svelte.ts`): the
preview shrinks above an open sheet, which takes 54 % of the screen at most. The
transitions' and the text's sheets start at 46 % and grow, when their top is pulled up,
to what their tab shows, always leaving a preview of 160 CSS pixels. Sheets that have
nothing to show on the preview (the export's…) darken it instead, up to 80 %.

**Edges that hold on the timeline** (decision 0148, `gestures/edgeMagnet.ts`): the edge
of a clip, a title, a subtitle or a sound that a finger moves lands on the edges of the
clips of every lane, on the start of the timeline, on the playhead and on the beats,
when it comes less than 9 CSS pixels from them. It is then exactly on that moment, even
between two frames: a title that lands on the end of the video ends with it. A yellow
line crosses the lanes, the phone clicks, and the edge stays until the finger is 16 CSS
pixels away. A title or a sound moved whole lands by its start or by its end. On the
main track, a clip's end does not land on the clips after it, which move with it, and
its start lands on the playhead only.

**Vibrations and the back button** (decisions 0147 and 0148): `MainActivity.kt` gives
the page the phone's vibrator (`HapticFeedback.kt`, `window.KadrHaptics`), with
Android's predefined clicks marked as touch feedback: a phone set to give none stays
still. The `VIBRATE` permission is granted without asking. A light click goes with a cut
the playhead passes while a finger slides the timeline, a keyframe tapped, a new place
while a clip is reordered and a slider that passes its steps or the value changing
nothing; a firm one with a guide, an edge that lands and the long press that lifts a
clip. `adb shell dumpsys vibrator_manager` lists the vibrations played last (and those
of the phone's other apps: never copy it anywhere). The phone's **back button** asks the page first (`window.kadrGoBack`,
`state/backSteps.ts`): it closes the open sheet or panel, leaves the full screen, then
lets the selection go, closes the project, and only then leaves the app.

**The page and the phone.** `MainActivity.kt` handles every change of the phone it can (its
direction, size, letters, language, dark mode: `configChanges` in the manifest) without
starting the page again. When Android starts it again all the same, `start_page`
(`page_commands.rs`) gives the new page the open project and the export under way, and
the analyses that were running stop. An export finished meanwhile still goes to the
gallery, at the next start at the latest. The app says so when Android closed Kadr while
files were being chosen: those files are lost (`PickMark.kt`).

- **The screen stays on** only while something runs that needs it: playing, loading,
  exporting, analysing, measuring (`needsScreenOn` in `state/screenOn.svelte.ts`,
  `PhoneScreen.kt`).
- **Status bar, navigation bar and keyboard.** Android's web view gives a page the bars'
  heights (`env(safe-area-inset-*)`) only since version 136, and makes room for the
  keyboard only since 139; the API 36 emulator has 133. `ScreenEdges.kt` therefore gives
  them to the page (`window.KadrScreenEdges`), `state/screenEdges.ts` writes them in the
  style sheet, and `--safe-top` and `--safe-bottom` (`mobile.css`) take the larger of
  the two answers. A full-screen page uses these two, never `env()` alone.

Checked on the API 36 emulator (2026-12-22) with real touches:
- A new project from the photo picker with one video, then with twelve at once, which
  came in the order they were chosen.
- Playing, dragging the timeline, and the back button: the sheet, the selection, then the
  project.
- The transitions' sheet: its six tabs, their tiles showing the user's own pictures, one
  transition applied, then put at 10 cuts.
- The text sheet: its six tabs (33 templates, 34 fonts, 24 effects, 29 animations, *My
  styles*), a title placed with the centre guides, one undo step per drag, then resized
  and turned with two fingers.
- Every tool's sheet opened; neither the status bar nor the keyboard covers anything.
- Bigger letters, another display size, the page reloaded, the app left and opened again:
  the project was kept each time. The screen was kept on only while playing.
- An MP4 export of 31 s with transitions and titles, into the gallery (`Movies/Kadr`).

None of it has run on a phone yet. The checks told below, dated before, were made with the
layout before decisions 0146 and 0147: the edits are described as they were tapped then.

**Subtitle cues on the timeline** (phase 9i): the timeline grows by one 30-pixel
lane per subtitle track, each cue a block with its words. A tap selects a cue;
tapping it again, or *Change the words* in the tools, opens a
sheet with its words (line breaks and `<i>` / `<b>` kept), sent with *Save* only
(`setSubtitleCue` with the text, for the project the sheet was opened in). The
selected cue shows a handle on each edge: dragging one moves that edge (a finger
lifted there without moving is still a tap, so a second tap on a short cue opens
its words), on a frame start, between the cues around it (the engine refuses
overlapping cues), never before the timeline's start nor past the project's
end, and letting go sends it
(`setSubtitleCue` with that edge only). Nothing else moves. With a cue selected,
*Split* cuts it at the playhead (its words shared between the halves at the space
nearest to the cut, `split_cue_text_at_fraction`) and *Delete* removes
it, the later cues staying where they are (`removeClips` without `closeGaps`).
The geometry and the requests are pure functions
(`apps/mobile/src/lib/editing/subtitleLanes.ts`), tested with the editor's state
(`editorSession.test.ts`). Adding a cue by hand and the subtitles' style came with
phase 9q (below).

Checked on the API 36 emulator (2026-12-16) with real touch events through
DevTools, on the three cues the automatic subtitles had made:
- The lane showed above the video, each cue with its words.
- A tap selected the cue under the playhead.
- Dragging its end handle 60 px (one second) moved its end from 5.41 s to
  4.40 s, a frame start, and left the next cue at 5.41 s.
- A second tap opened its words, which *Save* changed, with a line break; the
  preview showed them on three lines.
- *Split* at 2 s gave "And so, my fellow" and "Americans: ask not what".
- *Delete* removed the second half and left the later cues in place.
- A tap on the video lane still selected the video.
The second tap first failed: it landed within reach of the short cue's handle
and was taken as a drag that never moved, so the words never opened.

**Blur by tracking** (phase 9j, [decision
0140](decisions/0140-mobile-blur-and-contextual-tools.md)): *Blur* on a video
clip without blur goes straight to drawing; on a clip with blurs it opens their
sheet. A finger draws the box on the preview, moves it from inside or resizes it
by a corner; a panel in place of the tools says what to do, then *Follow*, the
progress and *Stop*. The analysis is the computer's (`kadr-app-backend`'s
`tracking_job` and `blur_results`), on MediaCodec's frames. The sheet lists each
blur: whether it hides the face here, its moments to check (hatched along the
clip's bottom on the timeline, red where the face was lost), *Next moment to
check*, *Correct here* (draw again there, then *Follow again* or *Only this
frame*), the look, the strength, the shape and *Delete*.

While the box is placed, **two fingers zoom into the preview** (decision 0149,
`preview/previewZoom.ts`), up to 8 times, and move the picture; one finger still draws,
moves and resizes the box, and moves the picture when it starts beside the box. The
button in the corner of the preview goes closer on the box (2×, 4×), then shows the
whole picture again. The web view enlarges the picture it has, and asks for one with up
to twice as many pixels a side once the fingers are off. Nothing of the project changes.

Checked on the API 36 emulator (2026-12-21) with real touch events through
DevTools, on the first 8 seconds of the tracking benchmark
(`scripts/generate-tracking-benchmark.ps1`: a 200 × 240 pattern moving over a
still picture, its path known):
- A tap selected the clip and the tools became *Split*, *Blur*, *Delete*.
- At 0 s, where the pattern moves 10 px per frame, a box drawn with a margin of
  10 px was followed and lost after 0.67 s. The computer's `track_video` loses
  the same box at the same frame, within 0.1 px: the tracker's limit (see
  docs/tracking-and-blur.md, "Limits"), not the phone's. The sheet said
  "1 moment to check: the face may show there" and the timeline hatched it red.
- *Correct here* at 2.5 s, a box drawn there and *Follow again* gave "Blur
  corrected." with nothing left to check. At 40 moments the box was 3.7 px
  from the pattern on average, 11.2 px at worst (the computer, same box:
  3.8 px and 11.8 px).
- The strength slider, dragged with a finger, went from 30 to 91.
- The export (240 frames, H.264 and AAC, moved into `Movies/Kadr` in 46 s),
  compared with the source with FFmpeg's `psnr` (both tagged BT.709): 12.5 dB
  inside the moving box at every moment checked from 0.1 s to 7.9 s, the box
  well blurred, and 53 to 69 dB in a still corner.
Two drawing bugs were found there and fixed: on the phone's small preview a
corner of the box took the finger over most of the box, which could then not be
moved (a corner now reaches at most 30 % of the box's shorter side), and the
panel's hint changed height when the overlay came, which resized the preview
under the finger (a box drawn 260 px high came out 224 px).

**Media and music** (phase 9k, [decision
0141](decisions/0141-mobile-media-music-and-reordering.md)): the plus over the
timeline's right end (*Add* in the checks below) opens the photo picker for videos
and photos, several at once, and inserts them one after the other at the main track's cut
nearest the playhead (`InsertTimeInTrack`, then the clips, one undo step); a clip
added alone is selected. *Music* opens the *Music and sounds* sheet (below); so does a
tap on *Add a sound*, the empty lane shown while the project has none. Its first line,
*From my phone*, opens the system's file picker for a sound and starts it at the
playhead on a sound lane under the main track. Each sound shows its
**waveform** (decision 0147): `get_waveform`, the computer's (`waveforms.rs`, moved
into `kadr-app-backend`), made once per file and kept while the app runs, drawn as
thin bars that follow the clip's speed and direction (`editing/waveformBars.ts`).
`MediaPickerPlugin.kt` copies the chosen files into `Media/` (as `<name>.part` until
they are whole), and rewrites a HEIC photo, or one stored on its side with an EXIF
orientation, upright (`ImageDecoder`): the engine reads PNG, JPEG and WebP as stored. The
rewritten photo is a JPEG, or a PNG when it is transparent, made smaller above the area
of 4320 × 3240 pixels or 8192 pixels on a side (`PhotoSizes`). Leaving the project stops
the copies and deletes what they had written. A tap selects a sound; the selected
sound follows a finger along its lane, its handles trim it, and *Split* and
*Delete* leave the rest of its lane in place. A long press (450 ms) on a
main-track clip turns the track into a row of blocks, one per clip; the clip
goes where the finger lets it go (`MoveClipInTrackOrder`, its cues with it). The
speaker just before the first clip, which slides away with it, silences the videos
of the main track and leaves the music playing (`setTrackMuted`); in a project where
another track is silenced, as it did to all of them before 2026-12-25, a tap turns every
sound back on (`setAllTracksMuted`), which nothing else on the phone does. Otherwise,
without a sound in the main track's videos there is no speaker.

**Music and sounds** ([decision
0156](decisions/0156-music-and-sound-search.md), "On the phone"): `FindSoundSheet.svelte`
looks for music and sound effects on the internet by a genre, a mood or a noise.
A tap on a row plays it, one at a time (`$desktop/sounds/soundListener.ts`, a `blob:`
address, hence `media-src` in the page's security policy); the plus adds it where the
playhead was at the tap, music ending with the video. The state is
`state/soundFinder.svelte.ts`, the commands `sound_search_commands.rs`, and the
search itself the crate `kadr-sounds`, the desktop's. The sentences are the
desktop's messages (`translateDesktopText`): a word changed there changes here. Once
an export is finished, its sheet offers the credits its sounds owe
(`state/exportCredits.svelte.ts`).

A debug build asks a server of the computer instead of the sites when
`KADR_SOUND_SITES_PORT` names its port. The tests (`tests/found_sounds.rs`) give the
port to `SoundSearch::on_local_server`: they never reach the internet.

Checked on the API 36 emulator (2026-12-21) with real touch events through
DevTools and taps in the system's pickers (`adb shell input tap`), on a project
started from a 4-second video with a 440 Hz tone:
- *Add* at 3.5 s, then a photo stored 640 × 480 with EXIF orientation 6: the
  photo came in after the video (4 s to 9 s), copied as a 480 × 640 JPEG with
  its red bar on top and no orientation left, named `IMG_<date>.jpg` (the photo
  picker hides the file's name). *Add* at 0 s with a video put it before the
  first clip, the first clip moving to 9 s.
- A long press on the photo turned the track into blocks; dragged to the left,
  the photo became the first clip (0 s to 5 s) in one undo step.
- *Music* at 1 s, then an MP3 in the document picker (Audio, then its folder):
  a new sound lane, the sound from 1 s to 4 s, selected, with *Split* and
  *Delete*. A drag moved it to 2 s, its end handle trimmed it to 4.5 s, and the
  speaker muted both tracks and turned them back on.
- The export (270 frames, H.264 and AAC, 89 s): FFmpeg found the MP3's 1 kHz
  tone only from 2 s to 4.5 s and the video's 440 Hz tone only from 5 s, the
  photo upright and letterboxed at 1 s, and the video's frame at 6.5 s at
  44.5 dB from its source at 1.5 s.
- Seven undos took back each step one at a time, to the starting project.
A tap 6 px right of the speaker was taken by it (WebView snaps nearby taps onto
buttons), and muted everything: one undo puts it back. A HEIC photo was not
checked: the emulator's gallery has none.

**Titles** (phase 9l, [decision
0150](decisions/0150-mobile-titles-moved-and-pinched-on-the-preview.md)):
*Text* opens the text sheet (below) on a title that does not exist yet: the
first words or the first choice put a three-second title at the playhead's
frame (`addTitle`, on a *Titles* track above the videos). Each title track is
a 30-pixel lane above the subtitle lanes. A tap selects a title, and the
playhead comes onto it (after its entry animation) so the preview shows it
with its box, which fingers move, pinch and turn ("Placing on the preview"
above). The box is the rendered picture's
(`get_title_overlay`: the words rasterised, placed like the renderer places
them). On the lane, the selected title's handles move its edges and a finger on it
moves it, between the clips around it (`trimClip`, `moveClip`; nothing else
moves). *Split* cuts a selected title at the playhead and *Delete* leaves its
place empty.
The lanes and requests are pure functions (`editing/titleLanes.ts`), the
gestures' geometry too (`$desktop/preview/pictureGestures.ts`), and the tool's state
(`state/titleTool.svelte.ts`) is tested with a stand-in editor.

**Overlays** ([decision 0157](decisions/0157-overlays-on-the-phone.md)): *Overlay*
opens the photo picker on videos and photos, and lays what is chosen over the main
video from the playhead, at half its size and in the middle, one file after the other
(`MediaPlacement::Overlay`); the first one is selected. With nothing on the main track
yet, it says to add a video first. An overlay is an ordinary clip on a video track above
the main one: any such track holding a video, a photo or a freeze frame is an
**overlay lane**, under the title lanes and above the subtitles', the computer's
included. Lanes are 36 pixels high up to three, then share the same 120 pixels, for the
preview to keep its own.
None of these tools puts an overlay past the end of the main video, which would go on
over black: a file added is cut there, or comes back to end with it when less than a
second would be left, the next ones starting again on a lane above.
On its lane, an overlay is a small filmstrip. A tap selects it and brings the playhead
onto it; its handles move its edges, never past the ends of its file at its speed; a
finger on it moves it between its neighbours, with the edges that hold (decision 0148).
On the preview, it has the box of "Placing on the preview" above. *Split* cuts it alone and
*Delete* leaves the rest where it is, its lane going with it when it was alone there.
Made slower, it goes to a lane above rather than run into the next one; its copy goes
after it, or with it, moved a little, where the main video ends; *Reset* gives it back
half its size, and the picture sheet has no *Background* for it.
*Move on top*, on a clip of the main track, lays it over the others, which close up with
the subtitles as when it is deleted, and says so when subtitles went; *Move to the
video* puts an overlay back at the cut nearest the playhead, filling the picture. Each is
one undo step (`kadr_app_backend::editing::overlays`). The lanes and the requests are
pure functions (`editing/overlayLanes.ts`).

**The text sheet** (`TextSheet.svelte`) holds everything about a title: its words in a
field that stays on top, above the keyboard too, then six tabs. *Templates*, *Effects*
and *Animations* (in, out, loop) are grids of tiles that move, *Fonts* names each
drawn in its own font, *Style* ready looks, then colours and sliders for the text, its
outline, glow, shadow and background, and *My styles* the looks saved on the phone
(`title-style-presets.json` in the app's own folder). It opens under half of the
screen, so the title can still be moved on the preview, and pulling its top makes it
taller ("Sheets and the preview" above). Typing and the *Style* sliders are shown as
trials (`tryWords`, `tryOut`); the words are one undo step once typed. The tiles'
pictures come from `get_text_tiles` (`text_commands.rs`); one player asks for them
(the desktop's `titles/tilePlayer.ts`): only tiles on screen, at most 12 pictures a second, one
request at a time, each cycle kept in bounded memory, nothing while the preview plays.

Checked on the API 36 emulator (2026-12-21, before the text sheet replaced the
sheets for words, style and animation) with real touch events through
DevTools, on a 720 × 1280 video of 8 s:
- *Text*, words typed, *Big word* and *Add* put a 3 s title at 1 s on a new
  *Titles* track; the preview showed its dashed box.
- A finger moved it up (one undo step, `changePosition`); two fingers pinched
  it to 0.6 and turned it 20° (`changeTransform`).
- *Style*: *Bold outline*, then the yellow swatch; *Animation*: *Pop* in,
  *Fade* out.
- On its lane, a finger moved it 0.67 s later and its end handle shortened
  it to 2.5 s, nothing else moving.
- The export (H.264 and AAC, 8 s, in `Movies/Kadr` in 20 s), read with FFmpeg:
  the yellow, outlined, turned words at 3 s, none at 1 s nor at 4.5 s, and
  half faded at 3.9 s.

**Transitions** (phase 9o, [decision
0151](decisions/0151-mobile-transitions-at-cut-marks.md)): each cut of the
main track has a small white mark in the lane's middle, with a bow tie when the
cut has a transition and a line otherwise (none is drawn under the selected clip's
handles). A tap on it (within 16 CSS pixels), or *Transition* with a clip
selected (the cut after it, or its start for the last clip, with *Start* and
*End* to switch), opens a sheet for one edge. Since decision
[0154](decisions/0154-many-transitions-and-borrowed-pictures.md), it shows
every style in six tabs, as tiles moving the cut's own two pictures
(the desktop's `lib/transitions/`: the drawings by style, one shared clock), then the
duration and the direction, and *Apply to every cut*. The duration goes from
0.1 s to the longest one with real pictures, 1.5 s at most
(`editing/transitionDurations.ts`). A cut's transition is the entry of the
clip after it (decision 0058); each change plays once on the preview, which
then rests in the transition's middle. The edits are the phone's own
(`setTransitionAtCut` and three others), the cuts and their marks pure
functions (`editing/cutMarks.ts`). A finger on a selected
clip's handle trims once it leaves a tap's reach, so a tap on a cut under a
handle still opens it.

Checked on the API 36 emulator (2026-12-21) with real touch events through
DevTools, on a 720 × 1280 video of 8 s cut at 4 s:
- A tap on the cut's mark opened the sheet on the first clip's *End*.
- *Fade* put a 0.5 s fade; the duration slider, dragged with a finger, made
  it 1 s; *Slide* and *Upwards* showed the incoming clip halfway up on the
  preview; *Apply to every cut* and *Remove* each made one undo step.
- The export with a 1 s *Zoom* (H.264 and AAC, 8 s, in `Movies/Kadr` in
  16 s), compared with the source with FFmpeg's `psnr`: 32 to 34 dB at 3.5 s
  and 5.5 s, 16 to 21 dB from 4.2 s to 4.8 s, where the picture zooms.

**A clip's picture** (phase 9n, [decision
0153](decisions/0153-mobile-picture-tool-and-clip-menu.md)): one sheet with a tab
per group, which the tools *Colour*, *Look*, *Frame*, *Background*, *Key*, *Blend*
and *Steady* each open on their own tab. *Colour*: exposure, contrast, saturation
and temperature, the rest under *Advanced*, each slider shown on the preview while
it moves and one undo step when the finger leaves it (`setClipColor`), and *Reset
the colour*. *Look* ([decision 0158](decisions/0158-ready-looks.md)):
the clip's own frame with each of Kadr's twelve looks, four tiles a row
(`LookTiles.svelte`, `get_look_tiles`), *None* first; a tap gives the look
(`choose_ready_look`, which writes its file into the app's `Looks` folder), and its
strength stays at the sheet's bottom while the tiles scroll. *Import a .cube file*
opens the system's file picker (`pickFile`, any file), copies the file into `Looks`
(`pick_look_file`, which refuses a file that is not a look) and gives it to the clip
(`choose_clip_lut_file`). *Reset the colour* leaves the look. In *Colour*, *Look* and
*Background*, *Apply to every clip of the video* beside the title makes the other clips
of the main video the same for that part (`copySettingsToClips`, one undo step); it is
not there for a lone clip nor for one laid over the video. The notice that follows has
its own *Undo* for six seconds (`editorSession.sayWithUndo`), above the open sheet;
when every clip was the same already it says so, without one. *Frame*: mirror
either way, a quarter turn, reset, and *Crop on the picture*, where a handle
in the middle of each edge of the picture on the preview crops that side
(`setClipCrop`). *Background*: none, a blurred copy and its strength, or a
colour. *Key*: a green or blue screen, or *Pick on the picture* and a tap on
the screen's colour (`pick_clip_color`), then similarity, softness and spill
removal. *Blend*: the nine modes. *Steady*: the stabilisation in the
background (`start_clip_stabilization`, the desktop's job, now in
`kadr-app-backend`), its progress and *Stop*, then its smoothing, on/off,
*Analyse again* and *Delete*. With no sheet open, fingers move, pinch and turn
the selected clip's picture on the preview ("Placing on the preview" above). **A
long press on a clip of the timeline, released without moving, opens its menu**
(moved, it reorders the track): *Duplicate*, *Freeze frame* (the picture at the
playhead held 3 s), *Replace* (a video from the photo picker,
imported and shown in one undo step, `replace_clip_video`) and *Mirror*, which are
in the tool row too.
The settings and requests are pure functions (`editing/pictureSettings.ts`,
`editing/clipMenu.ts`); the tools' states (`state/pictureTool.svelte.ts`,
`state/clipMenuTool.svelte.ts`) are tested with a stand-in editor.

Checked on the API 36 emulator (2026-12-21) with real touch events through
DevTools, and the system's pickers with taps:
- A long press on the second half of a cut video opened its menu.
  *Replace* opened the photo picker, and the green-screen video tapped there
  replaced the clip as one undo step (`replaceClipMedia`); *Undo* took the
  import away with it, *Redo* brought both back. *Duplicate* added a copy,
  selected; *Freeze frame* at 2 s held 3 s there; *Mirror* turned the
  test pattern's timecode around.
- *Key*, *Pick on the picture* and a tap on the green made `#00AF3E` the key
  colour: the screen went transparent on the preview, and the sheet came
  back open; the similarity slider went to 35 %.
- *Colour*: exposure 1.0, saturation 149 %, temperature 39 and, under
  *Advanced*, a 60 % vignette, all with a finger on the sliders.
- *Look*: the file picker's *Swap.cube* (a look swapping red and blue) was
  copied into `Looks` and shown.
- *Crop on the picture*: the left handle dragged 60 CSS pixels cropped 17.6 %,
  the top one 13.2 %; the cropped picture then fills the frame again, as on
  the computer. With the sheet closed, two fingers pinched the picture to 0.6
  and turned it 15°, one finger moved it, and *Background*, *Blurred* filled
  the frame around it.
- The export (15 s, H.264 and AAC), read with FFmpeg: at 1 s the cropped,
  turned picture with its colours, red and blue swapped, over its blurred
  copy; at 3 s the frozen frame; at 8.5 s the mirrored pattern on black where
  the green was; at 12 s the copy.
- *Steady* on a video shaken by up to 34 px a frame: the analysis's progress,
  then "Enlarged by 10 %"; the smoothing slider made it 1.5 s. In the export
  the motion from one frame to the next (phase correlation) fell from 31.5 px
  on average to under the measure's 4 px.
Found and fixed there: the long press opened the menu where the finger
lifted, and the click the touch sent next pressed *Replace*, opening the
photo picker. A tap that ends a gesture now lets that click die
(`gestures/ghostClick.ts`).
After merging 9k's media and music, checked again on a new APK: a long press
lifted in place opened the menu and left the order alone, the same press
dragged 200 CSS pixels to the left put the second clip first
(`moveClipInTrackOrder`), and a title's lane, the cut's mark and the mute-all
speaker shared the timeline.

**Format** (phase 9p, [decision
0152](decisions/0152-mobile-format-and-export-choices.md)): with nothing
selected, *Format* opens a sheet for the project's shape (9:16, 16:9, 1:1,
4:5; the shorter side is kept, `canvasInShape` of the desktop's
`projectShapes.ts`), its background colour (nine swatches) and its frame
rate, each one undo step that names only what changes (`setCanvasSize`,
`setProjectSettings`).

**A clip's sound and speed** ([decision 0142](decisions/0142-mobile-sound-and-speed.md)).
With a video or a sound selected, *Sound* opens a sheet with the clip's volume
(up to 200 %, or more when it is louder already), its fades in and out, five
ready-made voices (deeper, higher, robot, telephone, radio) whose effects are
listed with a switch and a bin each, *Even out the loudness* (−14 LUFS, measured
in the background with its progress and *Stop*, the desktop's `loudness_jobs`
moved into `kadr-app-backend`) and, for a video with sound on the main track,
*Extract the sound*, which puts it on a sound lane and selects it. *Speed* opens
another: 0.5× to 3× in one touch, a slider from 0.1× to 16× (logarithmic), five
ready-made speed curves, *Play backwards* and *Voices keep their pitch*. On the
main track the clips after it follow its new length in the same undo step
(`RemoveTimeFromTrack`, the reverse of `InsertTimeInTrack`); on a sound lane the
other sounds stay where they are.

Checked on the API 36 emulator with real touches, on `clip_a` (4 s, 440 Hz) and
`clip_b` (3 s, 660 Hz, added after it): a curve (`clip_a` 0–3.738 s, `clip_b`
following), none, 2× (`clip_a` 0–2 s, `clip_b` 2–5 s), the pitch switch off, the
slider to 0.44× (`clip_a` 0–9.091 s, `clip_b` after it) and back to 2×; `clip_b`
played backwards at 50 % with a 1 s fade in, the *Robot* voice with one of its
effects off, then none, then evened out (its volume went to 186 %, "Loudness
evened out."); `clip_a`'s sound extracted onto a lane (0–2 s, 2×, its pitch still
following the speed). The export (80 s on the emulator) plays 880 Hz from 0 to
2 s (440 Hz at 2× without keeping the pitch), then 660 Hz rising over a second
from 2 s; `clip_b`'s part measures −14.0 LUFS (FFmpeg's `ebur128`). Its frame at
2 s matches `clip_b`'s last frame (36.0 dB, 14.6 dB against its first) and its
last frame `clip_b`'s first (36.2 dB); its frame at 1 s matches `clip_a`'s at
2 s (37.9 dB, 25.8 dB against its frame at 1 s). Fifteen undos took every step
back one at a time, to `clip_a` alone at 0–4 s. Two undos in a row with the same
words ("Undone: change the speed") showed the second notice for half its time:
the screen now counts notices rather than comparing their words.

**Subtitles by hand, silences and beats** ([decision 0143](decisions/0143-mobile-subtitles-and-sound-tools.md)).
*Subtitles* (with nothing selected) opens a sheet that starts with the automatic
subtitles (below); under *By hand*, it adds a subtitle at the playhead and opens its
words, or imports an `.srt` file chosen in the phone's files (Android's document
picker, no permission; the copy goes to the app's `Imports` folder and is deleted
once read), its cues on a new subtitle track named after the file. With a cue
selected, *Style* changes its track's size, colour, bold, what is behind the
letters, top or bottom, and capitals, each one undo step that names only what
changes (`setSubtitleStyle`). The *Sound* sheet finds a clip's silences in the
background (the desktop's `silence_search` moved into `kadr-app-backend`; the
shortest one to shorten is 0.3, 0.5, 1 or 2 s) and cuts them out in one undo
step, the clips after it following; it also finds the clip's beats (the
desktop's `beat_jobs` moved too), drawn as thin marks on the touch timeline.

Checked on the API 36 emulator with real touches, on `pause.mp4` (6 s, 440 Hz
with 2 s of silence from 2 s) and `beats.mp3` (8 s, a 1 kHz click every half
second): the search found one silence (2.1–3.9 s, the 0.2 s pause kept), and
the cut left two clips, 0–2.1 s and 2.1–4.2 s; the music, added with *Music*,
got 15 beats at 120 BPM (0.503 s, 1.003 s…), marked on its lane; a cue added at
1 s (1–3 s) had its words changed, then its track went to the top, in a box, in
bold yellow capitals; `talk.srt`, picked in the document picker, came as a
track of three cues at the file's times, its first cue selected. The export
plays 440 Hz from 0 to 2.0 s and from 2.2 to 4.2 s with a click every half
second to the end, and shows the styled cue at the top and the imported cues
at the bottom (`<b>` drawn bold); fourteen undos stepped back to the single
clip. The first export attempt failed on the emulator's decoder ("giving a
sample to the decoder: ErrorUnknown"); the second, unchanged, passed.

With the keyboard up, the web view pans its visual viewport (by 336 px there):
a script that touches what `getBoundingClientRect` gives must subtract
`visualViewport.offsetTop`, or its first touch after typing lands elsewhere.

**Keyframes** (phase 9r, [decision
0144](decisions/0144-mobile-keyframes-and-projects.md)). With a clip or a title
selected, the diamond of the transport row keys its picture at the playhead:
position, size, rotation and opacity, in one undo step (`addKeyframes`). A
sound's keys its volume, and so does the diamond of the *Sound* sheet, *Volume
over time*, for a video. Filled, the diamond removes the keyframe. The timeline
marks the selected clip's keyframes with small diamonds, and a tap on one takes the
playhead there (decision 0147); the *Sound* sheet has two arrows for that. Once a
value has keyframes, changing it (a finger on the preview, a slider) sets one at the
playhead, as on the computer. Between two keyframes, *Curve* chooses how the change goes: steady,
starting slowly, slowing down, smooth, or jumping at the end
(`setKeyframesCurve`).

The keyframe under the playhead is the closest one **less than a frame away**:
the playhead stands on frame starts, and a clip may start between two.
`editorSession.edit` moves every value changed at the playhead onto that
keyframe (`movedOntoKeyframe`, `state/keyframeTool.svelte.ts`), so no tool makes
a second one beside it.

**Renaming and deleting projects** (phase 9r): each project of the home screen
has a *More* button. A name that another project has, whatever its capitals, is
refused, and so are the letters a file name cannot hold. Deleting is asked twice
and is final; the videos the project uses stay in the app's `Media` folder,
since other projects may show them. The back end refuses both for the project
being edited (`project_file_commands.rs`).

Checked on the API 36 emulator (2026-12-22) with real touch events:
- `clip_a (3)` was renamed "Plage été"; "PAUSE" was refused beside a project
  called "pause", and "a/b" could not be sent. *Keep it* kept `clip_a (2)`,
  *Delete* removed its file, and its video stayed in `Media`.
- The diamond keyed the five values at 0 s in one undo step; a pinch at 2 s set
  the size's second keyframe at exactly half; the arrows went from one to the
  other; *Slows down* eased the stretch; removing the keyframe at 2 s and one
  undo brought it back. In the *Sound* sheet, the volume was keyed at 100 % at
  0 s and 0 % at 3 s.
- In the export (4 s, H.264 and AAC, 55 s on the emulator), the picture's width
  is within a pixel of the curve at seven moments (720 at 0 s, 450 at 1 s, 360
  from 2 s), and the sound within 0.5 % of the source's level times the line
  from 1 to 0, silent from 3 s.
- The first keyframe was hidden by the clip's trim handle: the marks are drawn
  over the handles since.

A script's tap must send the finger's two events together: on a busy computer, one
that waits between them becomes a long press and opens the clip's menu.

Every change is one undo step, saved at once (the desktop's editing layer,
`kadr-app-backend`). *Export* opens a panel with a tab for **what to export**: the
**video**, a **GIF**, the **sound alone** or the **picture** at the playhead (phase 9p,
decision 0152). The video is an MP4 (H.264 and AAC, the phone's hardware
encoder; `kadr_engine::export_file` with MediaCodec). Sliders with named steps
(`StepSlider.svelte`) choose its resolution, the project's or 480p to 4K in its shape,
its frames per second, the project's or 24 to 60, and its bit rate, 5 to 100 Mbit/s or
*Auto*, the recommended one, which stands at its rank; HEVC is offered when the phone has
an encoder for it (`get_export_formats`, asked once when the sheet first opens). The
switch *Copy what is not edited* ([decision
0160](decisions/0160-copying-what-is-not-edited.md)), off at first and then remembered by
the phone, says what this export would copy of the videos without encoding it again
(`get_copy_estimate`), or why nothing; the compression is then that of the videos, and its
choice is hidden. The
sound is an MP3 (256 kbit/s, LAME compiled into Kadr, [decision
0126](decisions/0126-mp3-with-lame-compiled-into-kadr-on-android.md)); a GIF
240, 320 or 480 pixels on its shorter side at 10 to 25 frames per second, of
the whole timeline or, past a minute, of the minute from the playhead; a
picture in JPEG or PNG at the chosen size. All are named after the project,
with their progress and *Cancel*, and an estimate of the file's size that stays in sight
beside the button before it starts. Once it runs, only *Cancel* stops it, not a touch
beside the sheet nor the back button. An export that stops on a file the phone could not
read names it (`ExportEvent::Failed`, `unreadable_file_name`), for the user to replace or
delete its clip. The back end refuses at once (`check_file_export`, in
`ExportJobs::start`) what the phone cannot write. The sound is offered only
when the timeline has some. GIFs and pictures go to the gallery's
`Pictures/Kadr`.

Checked on the API 36 emulator (2026-12-21) with real touch events through
DevTools, on the 720 × 1280 project of the transitions' check:
- *Format*: *1:1* made the canvas 720 × 720, the orange swatch its
  background, *25* its frame rate and *4:5* 720 × 900, each one undo step;
  the preview showed the picture between orange bands.
- *Compression* appeared once the phone's encoders were measured (the first
  opening of the sheet).
- 1080p, 50 frames per second, *Sharper*, H.264: 1080 × 1350, 400 frames in
  8 s, 12.8 Mbit/s, the bands exactly `#F2A900`.
- A GIF of 240 px at 10 frames per second: 240 × 300, 80 frames, 8 s, in
  `Pictures/Kadr`; a PNG at 1080p and 2 s: 1080 × 1350, 40 dB from the
  video's frame there (the video is compressed).
- The emulator's software encoders refuse large pictures: HEVC at
  1080 × 1350 and H.264 at 4K (2160 × 2700) failed when the encoder started,
  and the sheet said so with the encoders' reasons. Its HEVC encoder starts at
  the small size the export's capabilities try, so HEVC is offered there.

**Automatic subtitles** (decision 0125, "Speech recognition" below): the *Automatic subtitles*
tool opens a sheet where the user chooses the language spoken (or lets the
model detect it) and the model, each with its size and whether it is on the phone
already. A model missing from the phone is downloaded only after the sheet has
said its size and where it comes from (huggingface.co, ggerganov/whisper.cpp), and
the user tapped the button that says so (*Download (60 MB) and start*); it is
then kept in the app's `SpeechModels` folder. The phone offers the **fast** model
first (`speech_commands.rs`, `PHONE_DEFAULT_MODEL`: 60 MB, about three times
quicker than the balanced one the desktop offers), until the owner's phone has
been measured. The sheet shows the stage (download, loading, the sound being
prepared, the speech being recognised) with its progress and a *Stop* button;
closing it, opening another project or leaving the editor stops the
transcription. The cues are added on a new subtitle track as one undo step
(`add_transcribed_subtitles`, refused if the sound moved meanwhile), and the
preview, the export and the touch timeline show them. The work is the desktop's (`kadr_app_backend::speech_jobs`), each app
choosing its model folder and the model it offers first.

**Playback has its sound** ([decision
0049](decisions/0049-mobile-editor-second-slice.md)): the back end mixes the project's
sound a second at a time (`get_timeline_sound`, the desktop's `TimelineSoundMixer`, so
the phone hears what the export writes: volumes, fades, sound effects), and the front
end plays it with Web Audio two seconds ahead (`soundPlayer.ts`). A long clip's sound
is decoded in **parts of ten seconds** around what is asked
(`kadr-engine/src/sound_parts.rs`), so Play starts at once and the memory does not
grow with the clip: three minutes of sound are kept, 70 MB. A clip with sound effects,
or at another speed with its pitch kept, is still made whole the first time it is
heard. The computer decodes whole clips, as before. The sound is the clock, as on the
computer (decision 0022): the frame player shows each frame in the slot in which its
sound is heard (`AudioContext.getOutputTimestamp`, which counts the output's latency,
about 0.3 s on the emulator), and skips the frames whose answer is expected after
their slot has begun, so a slow device shows fewer frames rather than each one late. A
web view whose sound does not start within 1.5 s plays on the screen's clock, silent.
Leaving the app (the screen turned off, another app) pauses.

**Exports go to the gallery** (decision 0049): once written, the export is moved into
the phone's gallery, in `Movies/Kadr`, or `Music/Kadr` for a sound
(`GalleryPlugin.kt`: a pending `MediaStore` entry, filled, published, then the app's
copy deleted; Android 10 and later need no permission for the app's own files), and
the sheet says where it went (`Movies/Kadr/<name>.mp4`; the gallery adds a number when
the name is taken, and Kadr the date and time when the gallery refuses it). Each
export is moved once, by its own thread or by the page (`export_follow.rs`), so one
that finishes while the page starts again gets there too. *Share* opens the system's
share sheet on it. On Android 9, writing there needs the storage permission
(`WRITE_EXTERNAL_STORAGE`, declared with `maxSdkVersion="28"`), asked for at the first
export (phase 9r, decision 0144): the export is copied into the public folder, indexed
with `MediaScannerConnection`, then deleted from the app's. Refused, it stays in the
app's `Exports` folder and *Share* sends it through the app's `FileProvider`. This
path is compiled but has not run on Android 9. On the computer, nothing moves and
nothing is shared.

The playhead always stands on a frame's start, and at most on the last frame's
(`lastFrameStartOf`): one tick before the end, the preview asked the file for a
time in the last frame's final microsecond, and MediaCodec, which rounds times to
microseconds and takes a frame starting a microsecond late as started, showed the
frame after the cut.

Android's photo picker hides the chosen file's own name and gives its number in
the gallery (`34.mp4`). The plugin (`MediaPickerPlugin.kt`) then names the copy
the way the phone's camera names videos (`VID_20261211_162503.mp4`), or the
project would be called "34". Only videos and pictures get such a name: a sound called
"01" keeps it. Names keep their accents, alphabets and emoji; only the letters a file
name cannot hold are replaced.

The **app's folder** is `/sdcard/Android/data/org.kadr.mobile/files` on a phone
(`getExternalFilesDir`: no permission, and `adb` reaches it with a release APK),
the app's local data folder on a computer (or `KADR_MOBILE_APP_FOLDER`):

| Folder | What |
|---|---|
| `Projects/<name>.kadr` | The projects |
| `Media/` | The videos they show: copies of the videos picked on the phone, or videos put there by hand (`adb push`) |
| `Exports/<name>.mp4`, `<name>.mp3` | The exports (`<name> (2).mp4` when the name is taken), until they are moved into the gallery (Android 10 and later) |
| `Proxies/` | The videos' proxies (decision 0046), at most 2 GB, the open project's aside |
| `Overviews/` | The timeline's thumbnails and waveforms, made once (decision 0077), at most 100 MB |
| `SpeechModels/` | The automatic subtitles' models, downloaded only once the user agreed (60 to 574 MB each) |
| `Movies/` | The trial's videos, measurement requests and reports ("Tauri app (trial)" below) |

Files left half written (`*.part`, `*.exporting`, `*.making`) are deleted the next time the
app starts.

**Trying it on the emulator** (the same steps on a phone, with `-Abi arm64-v8a`):

```powershell
./scripts/run-android-trial.ps1 -Abi x86_64 -BuildOnly
adb -s emulator-5560 install -r apps\mobile\src-tauri\gen\android\app\build\outputs\apk\universal\release\kadr-trial-x86_64-debug-signed.apk
adb -s emulator-5560 shell am start -n org.kadr.mobile/.MainActivity
adb -s emulator-5560 push video.mp4 /sdcard/Android/data/org.kadr.mobile/files/Media/
```

To hear (or measure) playback, start the emulator **without** `-no-audio`: without
a sound device its Web Audio clock crawls (0.18 s per second), so playback, which
follows that clock, runs in slow motion. To keep the computer quiet, turn the
emulator's media volume down (`adb -s emulator-5560 shell input keyevent
KEYCODE_VOLUME_DOWN`, fifteen times; `cmd media_session volume --set 0` did not
stick): Web Audio's clock runs the same.

The emulator's photo picker shows its own gallery, empty until a video is pushed
to `/sdcard/Movies` and the media scanner has seen it (`adb shell am broadcast -a
android.intent.action.MEDIA_SCANNER_SCAN_FILE -d file:///sdcard/Movies/<name>`);
the `Media` folder is the quicker way. **From a script**, through Chrome DevTools
as for the trial ("Measuring"), `window.kadrEditor` is the editor's state:
`createProject(<file name in Media>)`, `openProject(<file name in Projects>)`,
`seek(<ticks>)`, `splitAtPlayhead()`, `select(<clip id>)`, `deleteSelected()`,
`trimClip(<clip id>, "start" | "end", <new duration in ticks>)`, `undo()`, `redo()`,
`togglePlayback()`, `loading`, `tryOut(() => window.kadrEditor.edit(<request>))` and
`dropTrial()` (an edit shown on the preview and not made), `chooseExport()`,
`startExport("mp4" | "mp3" | "gif" | "png" | "jpeg", <choices>)`,
`exportChoices.choose({ kind, size, frameRate, megabitsPerSecond, codec, gifShorterSide,
gifFramesPerSecond, pictureFormat })`, `exportChoices.start()`,
`exportChoices.formats`, `format.open()`, `format.chooseShape(<shape>)`,
`format.chooseBackground(<#RRGGBB>)`, `format.chooseFrameRate(<"30"…>)`,
`exportState`, `shareExport()`, `openSubtitles()`, `chosenSpeechModel`,
`chosenSpeechLanguage`, `startTranscription(<allow the download>)`,
`transcription`, `stopTranscription()`, and for cues `select(<cue id>)`,
`selectedCue`, `retimeCue(<cue id>, "start" | "end", <ticks moved>)`, `openCueWords()`,
`cueWords` and `saveCueWords(<words>)`, and for titles `title.openNewTitle()`,
`title.type(<words>)`, `title.commitWords()`, `selectedTitle`, `title.open("words" |
"templates" | "fonts" | "style" | "effects" | "animations" | "presets")`,
`title.chooseTemplate(<id>)`, `title.chooseEffect(<id> | null)`, `title.overlay`,
`title.place(<clip id>, <values before>, <values after>)`,
`title.applySavedLook(<name>)`, and for
transitions `transition.openAtCut(<clip before>)`, `transition.openForClip(<clip
id>)`, `transition.target`, `transition.chooseKind(<kind> | "none")`,
`transition.setDirection(<direction>)`, `transition.setDuration(<ticks>)` and
`transition.applyToEveryCut()`, and for a clip's picture `picture.open(<tab>)`,
`picture.phase`, `picture.overlay`, `picture.setColor({ … })`,
`picture.chooseLook(<file name in Looks> | null)`, `picture.mirror("horizontally" |
"vertically")`, `picture.startCropping()`, `picture.crop(<before>, <after>)`,
`picture.setBackground({ kind, blurStrength, color })`, `picture.setKeyColor(<#RRGGBB>)`,
`picture.startPickingKeyColor()`, `picture.setBlendMode(<mode>)`, `picture.steady()`,
`picture.steadying`, and for the clip menu `clipMenu.open(<clip id>)`,
`clipMenu.duplicate()`, `clipMenu.freeze()`, `clipMenu.replace(<file name in Media> |
null)` and `clipMenu.mirror()`
(705,600,000 ticks per second). `window.kadrGoBack()` does what the phone's back
button does in the page, and answers whether there was a step to go back. DevTools'
`Input.dispatchTouchEvent` drives the timeline's gestures with real touch events.

### The link of a YouTube video

In the field of *Music and sounds*, the link of a YouTube video takes the search's place:
a card adds its sound at the playhead, as an MP3 file ([decision
0162](decisions/0162-the-link-of-a-youtube-video-on-the-phone.md)). `VideoPagePlugin.kt`
reads the page with [NewPipeExtractor](https://github.com/TeamNewPipe/NewPipeExtractor);
`kadr-sounds` (`video_pages.rs`) chooses the sound and receives it, the engine turns it
into MP3. The state is `state/videoSounds.svelte.ts` over the computer's
(`$desktop/sounds/videoSounds.ts`), the commands `read_video_link` and `add_video_sound`.
On a computer, the same app uses yt-dlp, as the desktop one does.

YouTube refuses the sound of about one visit in three, so Kadr reads the page up to five
times (decision 0162). *Added at the second visit* and *refused at the first one* are both
ordinary: judge a change here over ten links, never one.

**When YouTube changes** and videos are no longer read, a new version of the library is
needed. `adb logcat -s Kadr` says which part failed: *a video's page could not be read
(notUnderstood)*, or *a video's sound could not be added (VideoNotRead) … 403 Forbidden* for
every link. The files of jitpack.io are pinned by their SHA-256:

1. Change the version in `app/build.gradle.kts`, and run a build: Gradle lists the files it
   refuses.
2. Look at those files (`~/.gradle/caches/modules-2/files-2.1/com.github.TeamNewPipe`): the
   `.pom` and `.module` say what else the library now needs. A new dependency is a question
   for the owner; its licence is in its own `.pom` or repository, and goes in
   [THIRD_PARTY_LICENSES.md](../THIRD_PARTY_LICENSES.md).
3. Put their checksums (`sha256sum`) in `gradle/verification-metadata.xml`.
4. Build the APK and add the sound of a real link on the emulator: R8 removes what it
   believes unused, so only a release build tells (`app/proguard-rules.pro`).

Checked on the API 36 emulator on 2026-12-28, with the release APK: the sound of a film
of 2 min 30 was in the timeline 63 s after the button (1.5 s to read the page, 5 to
receive 2.4 MB, 56 to write the MP3), and one of 15 minutes. The same conversion, run
alone there, gave an MP3 in step with YouTube's sound (no shift seen, to 0.06 ms). Also
tried: an address refused, then read again; *Stop* in the middle of the download; the
links of another site and of a playlist; Android's own *Paste*; the same video a second
time (half a second, nothing received again); an export, whose sounds were where the
timeline puts them. The emulator's sound decoder is what takes the time there (LAME
alone writes 20 s of sound a second): the time on a phone is not known yet.

The plugin's unit tests run on the computer: `.\gradlew.bat
:app:testUniversalDebugUnitTest`, once an APK has been built (Tauri's CLI writes files that
Gradle needs).

### The editor on the emulator

On the API 36 emulator (x86_64, 1080 × 2400, 2026-12-11), driven with touch
events through DevTools, with the trial's vertical video (20 s, 1080 × 1920 at
30 fps, stored lying with a rotation, as phones record):

| Step | Result |
|---|---|
| Cold start (`am start -W`) | 1.22 s |
| New project from the video in `Media` | Upright 1080 × 1920 project, 30 fps, 20 s; first frame 2.5 s after the tap, its proxy made in the background within the minute |
| New project from the photo picker | 37.7 MB video copied and its first frame shown 0.74 s after the pick |
| Slide the timeline 240 px | Playhead exactly 4 s later (60 px per second) |
| *Split* at 4 s, select the first clip, *Delete* | 16 s clip at 0, starting 4 s into the file |
| Drag the start handle 1 s right, the end handle 2 s left | 13 s clip, file 5 s to 18 s; the dragged edge's frame shown during the drag |
| Undo, redo | The end trim undone and redone, each with its notice |
| Back to the projects, reopen | The 13 s cut back in 0.35 s, with a new history |
| Playback | 7.8 of 30 frames per second at the preview's full size (1079 × 1554), as the trial on the emulator ("Proxies on the emulator" below): the phone decides |
| *Export* | 26.1 s for 13 s (`c2.android.avc.encoder`, the emulator's software encoder), 9.7 MB |

The export, checked with FFmpeg on the computer: H.264 (`avc1`) 1080 × 1920 at
30 fps, 390 frames, 13.000 s, tagged BT.709 limited range; AAC 48 kHz stereo,
12.992 s (the sound's partial last AAC frame left out, as said above). Its
pictures against the source from frame 150 (5 s): PSNR 41.1 dB in Y, 40.3 and
40.1 in U and V (lowest frame 38.5); one frame earlier or later, 26 to 28 dB: the
cut is frame-exact. Its sound is the source's 660 Hz tone, at the same level
(-21.1 dB), with no phase jump in 13 s and a constant phase difference with the
source (a pure tone cannot show the offset beyond its 1.5 ms period; the engine's
device tests check sound sync with beeps).

**Into the gallery** (decision 0049, the same emulator, a 12 s project): the export
(13.8 to 17.7 s, 0.6 MB) is in `MediaStore` 2.8 s later, published
(`is_pending=0`), owned by `org.kadr.mobile`, in `Movies/Kadr/`, and the app's
`Exports` folder no longer holds it. The gallery's copy reads back whole (360
frames, 12.000 s). A second export of the same project is renamed by the gallery,
`VID_sync_flash_beep (1).mp4`, and the sheet says so. *Share* opens the system's
share sheet ("Sharing 1 file", the video's name, Quick Share, Drive, Messages,
Photos). Android 14 and later's sheet does not show the chooser's title. Android
9's path (the app's `FileProvider`) is not tested: there is no API 28 image on the
computer.

**Automatic subtitles and the sound alone** (decisions 0125 and 0126, the API 36
emulator, x86_64, 2026-12-16), with a 12.27 s vertical video (720 × 1280) whose
sound is a 1961 speech in English: the APK starts with whisper.cpp and the NDK's
`libc++_shared.so` inside it. The sheet lists the three models, none on the phone,
the fast one chosen, and says the download's size and source before its button.
*Download (60 MB) and start* (language detected): the download took 70 s, loading
the model 0.4 s, preparing the sound 3.9 s, recognising it 19 s (the emulator's
processor, which says nothing about a phone). Three cues were added on a new
subtitle track, the sentence word for word ("And so my fellow Americans, ask not
what / your country can do for you, ask what you / can do for your country."),
with the notice "3 subtitles added. Undo removes them all."; the preview shows the
cue under the playhead. One *Undo* removed all three ("Undone: add automatic
subtitles"), *Redo* brought them back. *Export*, *Sound only*: an MP3 in 4.2 s
(`lame`, 0.4 MB), moved to `Music/Kadr/Speech_test.mp3` (`MediaStore.Audio`,
`audio/mpeg`, 12,312 ms), the `Exports` folder empty after it. Read by FFmpeg on
the computer: MP3 48 kHz stereo at 257 kbit/s, 12.267 s (the source's length),
peak level -2.0 dB like the source's. *Share* opens the system's sheet with
`Speech_test.mp3`.

**Thumbnails** (decision 0049, the same emulator): with the trial's vertical video
(its proxy made), the timeline's 11 tiles on screen (39 × 70 CSS pixels, 103 ×
184 asked) are all drawn 0.17 to 0.21 s after the project opens; a thumbnail
asked alone takes a median 32 to 34 ms, the first of a sitting 60 to 250 ms. They
show the video's moments (its colour bars and moving line). With them on, the
flash-and-beep video still plays in sync: every beep on its second, frames drawn
on time within -12 to +21 ms of their sound, 208 to 232 of 360 frames drawn. That
video is black between its flashes, and its thumbnails, at whole seconds at the
starting zoom, are the white flash frames: a test video's look, not a bug.

The trial's measurements still run, now on the *Measure* screen: one run of
`run-android-trial.ps1 -SkipBuild -SkipInstall -Proxies Use -Runs 1` on the
vertical video measured the same preview area as 9e (1080 × 1485) and a scrubbing
p95 of 132 ms with the proxy (232 ms in 9e's sitting), playback failing as always
on the emulator (13.6 fps).

### Sound in sync on the emulator

On the API 36 emulator (x86_64, started with sound, media volume 0, 2026-12-11),
a 12 s vertical video (720 × 1280 at 30 fps) with a white flash and a 1 kHz beep
for 0.1 s at every whole second, played from the start at the editor's preview
size (1080 × 1481), driven through DevTools. A script hooks Web Audio's
`AudioBufferSourceNode.start`, finds the beeps in the sound actually scheduled,
and compares each frame's drawing time (`requestAnimationFrame`) with the moment
its sound is heard, both on the page's clock through the output's timestamp read
at that moment. Four runs on a quiet computer:

| | Result |
|---|---|
| Beeps | All 12 exactly on their second of the output's clock (0.0 ms): the mix places the sound where the timeline does |
| Frames drawn on time, against their sound | -15 to +27 ms, median 1 to 10 ms (a frame is drawn in the first screen refresh of its slot, 0 to 17 ms after it starts) |
| Every frame drawn, late ones included | Median 4 to 10 ms, p95 58 to 97 ms, at most 124 to 243 ms |
| Frames drawn | 142 to 203 of 360, 95 to 186 on time: the emulator's engine and transfers, as in 9f |
| Start | The sound and the first frame 0.55 to 0.69 s after the tap (the output starting) |
| Output latency | 256 to 296 ms, counted |

Before the editor skipped frames expected after their slot had begun, the same
video showed 3 frames on time of 149, the picture a median 187 ms (up to 420 ms)
after its sound: every frame asked while playback was behind arrived a round
trip late. A screen's own delay (the compositor, the display) is not counted on
either side; the beeps' and flashes' agreement on a phone is for the owner's ear
and eye.

The emulator's sound device is fragile under load: with a cargo build running,
its audio clock lost 1.5 to 2.3 s in 12 s (playback followed it, slower, as the
sound is the clock) and the first sound came up to 4 s after the tap. Measure
with nothing else building.

## Tauri app (trial)

`apps/mobile` is the start of the Android app: a Tauri 2 app (`org.kadr.mobile`,
product name "Kadr", Android 9 / API 28 and later) with a Svelte 5 front end built
for touch and a Rust back end, the crate `kadr-mobile`. Today it is the **trial**
that decided the mobile interface stays on Tauri's web view
([decision 0044](decisions/0044-mobile-interface-in-tauri.md)). It grew into the
mobile editor ("Mobile editor" above), and the trial is its *Measure* screen: it
opens a video as a one-clip project (`assemble_project_from_files`) and shows the
engine's preview frames (`PreviewRenderer`, MediaCodec on Android, FFmpeg on a
computer), with:

- a preview drawn with WebGL from the frame's YUV planes (the desktop app's
  `yuvFrameRenderer`, decoder and icons, imported as `$desktop/...`, not copied);
- play / pause at the clip's frame rate, previous and next frame;
- a scrub bar dragged with a finger, and a timeline strip under it that follows the
  finger and zooms with a two-finger pinch;
- measurements, in the app's one dark theme (decision 0145).

### Building and running it

One command builds, signs, installs, copies videos and measures, on the emulator or
on a phone:

```powershell
./scripts/run-android-trial.ps1 -Serial emulator-5560                  # the emulator (x86_64)
./scripts/run-android-trial.ps1 -Serial <phone> -Abi arm64-v8a         # a phone over USB
./scripts/run-android-trial.ps1 -Serial <phone> -Abi arm64-v8a -SkipBuild -Transport invoke
./scripts/run-android-trial.ps1 -Serial emulator-5560 -SkipInstall -Video C:\videos\phone.mp4
./scripts/run-android-trial.ps1 -Abi arm64-v8a -BuildOnly             # only the APK, no device
```

**On a phone that holds projects, do not let the script install.** When the phone's Kadr was
signed on another computer, or this one has lost its debug key, the script uninstalls it, and
the projects go with it. Use `-BuildOnly`, then `adb install -r`, which refuses another
signature without erasing anything, then the script with `-SkipInstall`.

Each video is measured with and without its proxy (`-Proxies Both`, the default;
`Use` or `Off` for one of them; see "Proxies"), two frames asked ahead
(`-FramesAhead`, what the app uses since decision 0044; `2,3,4` measures each depth,
see "Pass criteria"), `-Runs` times each (3 by default), each time from a cold
start, with a pause of `-CoolDownSeconds` (30 by default; `0` on the emulator)
before each measurement but the first and the order reversed every other run, so a
phone heating up does not always slow down the same videos and settings. The script
records the device's thermal status, temperatures and processor frequency caps
before and after each measurement. `-Transport invoke` measures the other way frames
can travel (see "Measuring"). With the defaults that is 12 measurements: count about
half an hour on a phone after the build, plus the time the app takes to make each
video's proxy at its first measurement.

It needs what "Setting up the toolchain" lists (SDK, NDK in `NDK_HOME` or
`ANDROID_NDK_HOME`, the Rust target of the ABI), `JAVA_HOME` (Android Studio's
`jbr` folder), Node.js 20.19+ and, without `-Video`, FFmpeg's command line for the
two test videos it makes (20 s of detailed 1080p at 30 fps with B-frames and AAC,
and a vertical 1080 × 1920 one stored lying with a rotation, as phones record). The
device's screen must be on and unlocked when the script starts: the web view only
draws while it is shown. The app then keeps the screen on while it is shown, so a
phone's screen timeout cannot stop a measurement halfway. The script's own help
(`Get-Help ./scripts/run-android-trial.ps1 -Detailed`) lists every option.

**On a phone over USB** (the owner's Samsung, 2026-12-10): USB debugging must be on
in the developer options, and Samsung's *Auto Blocker* (Settings, Security and
privacy) off, or the phone refuses USB debugging and Windows sees only a media
device. The USB link dropped several times during that run: the phone vanished
from Windows, or stayed there as a media device without its debugging interface.
A drop fails the measurement under way and every one after it in the same call.
Measure one at a time instead (`-SkipInstall -Video <one> -FramesAhead <n> -Runs 1
-CoolDownSeconds 0`), each once `adb devices` shows the phone again, or use
wireless debugging (`adb pair`, then `adb connect`, with the address as `-Serial`).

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
3. `adb install -r` it (the script stops if a Kadr signed with another key is
   installed: removing it would erase its projects), start it once (`am start -n org.kadr.mobile/.MainActivity`), and
   `adb push` videos into its folder,
   **`/sdcard/Android/data/org.kadr.mobile/files/Movies`** (Tauri's `video_dir()`, the
   app's own external folder). `adb shell` can write and read there on every phone,
   and a release APK is not debuggable, so `run-as` (the app's private folder) is no
   option.

A measurement request in that folder (the script's) opens the *Measure* screen
when the app starts; otherwise the app opens on the projects, and *Measure* opens
that screen, which lists the videos of the folder (the *Videos* button) and opens
the first one. On a computer, `npm run tauri dev` in `apps/mobile` (port 1421)
runs the same app with FFmpeg; its folder is `trial` in the app's local data folder,
or `KADR_MOBILE_TRIAL_FOLDER`.

### Measuring

A measurement plays a fixed number of frames at the clip's frame rate, then jumps to
scattered times (scrubbing), first at the preview area's size in device pixels, then
at half of it. It starts:

- from the *Measure* screen;
- from a script: a file `measure-request.json` in the app's folder, read and deleted
  when the app starts (the script writes it and starts the app cold);
- through Chrome DevTools (the `web-inspector` feature turns the web view's
  debugging on in release builds; `chrome://inspect`, or
  `adb forward tcp:9222 localabstract:webview_devtools_remote_<pid>`):
  `await window.kadrTrial.measure({ playbackFrames: 150 })`, and
  `window.kadrTrial.state()` for what the app shows.

The request (every field optional):

```json
{ "video": "trial-1080p30.mp4", "playbackFrames": 150, "scrubJumps": 100,
  "framesAhead": 2, "transport": "protocol", "proxies": "use",
  "reportName": "emulator-1080p", "label": "Pixel 9, Android 16" }
```

`transport` says how frames travel: `protocol` (a plain `fetch` from the app's own
URI scheme, `kadr-frame`, served by `frame_protocol.rs`; the default, and what the
app uses outside measurements, since it measured faster) or `invoke` (Tauri's
command); see "How a frame travels" below. The report's `request` names the one
used. `proxies` says whether the preview reads the video's proxy (`use`, the
default) or the video itself (`off`); either way the app first waits until the
proxy is made (see "Proxies"), so making it never runs during a measurement, and
the report's `proxy` says what it was (`ready` with its size, `notNeeded`,
`failed`).

The report (format 4) is saved as `measurements/<reportName>.json` in the app's
folder (written to a `.partial` file, then renamed: a file with the final name is
complete) and its summary is logged: `adb logcat -s Kadr`. `adb shell cat` or
`adb pull` reads it. A measurement that fails (a video the phone cannot open, an
error during the run) is logged too and leaves `measurements/<reportName>.failed`
with the reason: the script warns, goes on with the next measurement and fails at
the end. The script copies each report to `-ReportFolder` (default
`%TEMP%\kadr-android-trial`), adds `<reportName>.device.json` (cold start, memory,
APK size, frames ahead, heat before and after), prints a table with the verdicts,
and ends with one line per measurement and preview size.

What is measured, for every frame (all in milliseconds unless said):

| Field | What it is |
|---|---|
| `waiting` | Time the request waited in the back end for the preview thread (requests are answered in order, one at a time) |
| `rendering` | The engine's `PreviewRenderer::render_frame` (decode, compose, convert to YUV, shrink) |
| `encoding` | Copying the YUV planes into the answer |
| `roundTrip` | From asking (`invoke` or `fetch`) to the bytes in JavaScript |
| `transfer` | `roundTrip` minus the three engine times: the IPC, both ways |
| `requestLeg`, `answerLeg` | `transfer` split at the moment the back end received the request (both sides read the device's clock: `performance.timeOrigin` and `SystemTime`) |
| `bytes` | The answer's size (20-byte timing header + width, height and the Y, U, V planes) |
| `decode` | Reading the answer's header and planes in JavaScript |
| `drawCall` | The WebGL calls (`texImage2D` × 3, `drawArrays`); they return before the GPU does the work |
| `uploadAndDraw` | From the draw call to a WebGL fence placed after it being signalled: the planes uploaded and the frame drawn. The page polls the fence between tasks, so a busy page adds to it (during playback the next frame arrives meanwhile) |
| `tauriCost` | What the web view costs that a native interface would not: `roundTrip − waiting − rendering + decode + uploadAndDraw` |
| `interval` | Between two frames shown (playback) |
| `latency` | Scrubbing: from the request to the frame displayed, taken as the screen refresh after the animation frame it was drawn in, or the fence if later |

Playback works in slots of one frame's duration from the first frame shown, with
`framesAhead` requests waiting at the back end. A frame is **late** when it is drawn
in an animation frame after its slot, or when the GPU finishes it after its slot
(it would reach the screen with the next frame, or after it); a frame whose slot is
over before its turn comes is **skipped** (never asked for). **On time** = shown
and not late; **dropped** = skipped + late. Once playback falls behind, every frame
counts as late: slots are never moved, as a player keeping time with the sound would
not move them. With `framesAhead` = N, at most N frames are shown per round trip, so
a round trip longer than N slots means falling behind (see "Pass criteria"). The
frame rate reached is the frames shown, late ones included, per second between the
first and the last. Summaries give the median (p50), 95th percentile, maximum and
mean.

The report's `startup` gives, on the device's clock, when the page started
(`performance.timeOrigin`), when the GPU had drawn the first frame, and the steps in
between (videos listed, video opened, first frame received). The script starts the
app with `am start -W` after reading the device's clock in the same shell
(`$EPOCHREALTIME`), so **cold start** = first frame drawn − that time, the process
stopped before. It also reads `dumpsys meminfo` after the measurement: the total
PSS of the app's process and of the web view's renderer (a sandboxed process of
the WebView package that the app binds, found with `dumpsys activity services`).
The logcat lines `preview thread ready in … ms` and `opened … in … ms` time the
engine's part of the start.

How a frame travels, since it decides the numbers. With `invoke`, Android's web
view cannot give a request's body to Tauri, so the request goes through
`postMessage`; an answer of 1 KB or more is not sent back in that message: Tauri
stores it, tells the page through an `eval`, and the page fetches it from Tauri's
custom protocol (`plugin:__TAURI_CHANNEL__|fetch`, served by
`shouldInterceptRequest`, which copies the bytes through the JNI into a
`ByteArrayInputStream` that the web view reads). With `protocol`, the page fetches
the frame directly (`http://kadr-frame.localhost/frame?time=…&width=…&height=…`):
one request through `shouldInterceptRequest`, no `postMessage` and no `eval`, the
same copies. The editor adds `&trial=…` to see the frame as an edit would make it
(decision 0147): the edit request's JSON, each byte as two hexadecimal digits, so
that nothing in it has to be escaped. A trial that cannot be read answers 400; one
the project refuses gives the frame of the project as it is.

### Pass criteria

In `src/lib/measurement/passCriteria.ts`. They were set after a first exploratory
round (2026-12-04: on the emulator, where a preview-size frame's transfer was then
known to take 57 to 81 ms and the draw was still timed by its WebGL calls alone,
and a first try on Windows) and before the recorded rounds below; the limits have
not changed since. Every report gives a verdict per preview size, and **the preview
area's own size decides** (half the size is a fallback, shown for information):

| Criterion | Limit | Why |
|---|---|---|
| Playback: share of frames shown in their slot | ≥ 95 % | At 30 fps, one dropped frame in 20 is already visible as a stutter |
| Playback: p95 interval between frames shown | ≤ 40 ms at 30 fps (1.2 slots) | A frame held for two slots (67 ms) more than once in 20 frames reads as jerky |
| Scrubbing: p95 from request to frame displayed | ≤ 150 ms | Beyond that a dragged playhead visibly lags the finger |
| The cost Tauri adds (`tauriCost`), p95, during playback and while scrubbing | ≤ 10 ms | A third of a 30 fps frame: headroom (see below) |

The interval limit scales with the clip's frame rate (1.2 slots), so a 60 fps clip
is held to 20 ms. The Tauri cost is judged during playback (frames in flight, the
page busy) and while scrubbing (one frame at a time).

Reading the verdicts:

- **Smooth** (`playbackAndScrubbingPassed` in the report, "Smooth" in the script's
  summary) is the first three criteria: what the user sees. **All criteria** adds
  the Tauri cost.
- **The Tauri cost is each frame's delay, not throughput taken from the engine.** It
  counts both legs of the IPC, reading the answer, the GPU's upload and draw, and in
  playback whatever else the page does meanwhile. During playback the transfer runs
  on the web view's threads while the preview thread renders the next frame, so it
  only slows playback down when the round trip outgrows the frames asked ahead, or
  when the processor is saturated; it adds directly to a scrubbing jump, which waits
  for one frame. At preview-size frames (0.6 to 1.8 MB) it failed even on Windows
  with an RTX 4060, at 11 to 25 ms, while every frame there was on time: **a phone
  is not expected to meet it**, so "all criteria" is out of reach at these frame
  sizes. Read it as the headroom left for heavier previews (effects, several
  tracks, 60 fps), and judge smoothness by the first three.
- **On time depends on the frames asked ahead.** With N frames asked ahead,
  playback shows at most N frames per round trip, and once the round trip passes N
  slots (67 ms at 30 fps for 2) every frame is late: the share on time falls from
  most frames to almost none within a few milliseconds of round trip. The script
  measures 2, 3 and 4 ahead (`-FramesAhead`), and the depth that plays best counts:
  it is the one an app would use.
- **Scrubbing's p95 is taken by nearest rank** over 100 jumps per size (the 95th),
  and a jump's latency moves in screen refreshes (16.7 ms at 60 Hz): a p95 within a
  refresh of 150 ms is a draw. The script shows how many jumps were slower beside
  it. (Until 2026-12-10, 30 jumps: the p95 was the second-worst.)

### Measurements

Made on 2026-12-04 on the Android emulator, and on Windows for comparison, then
again on the emulator on 2026-12-10 after a review ("Review round" below), and on
the owner's phone that night ("On a phone" at the end of this section), which
decided: the mobile interface stays in Tauri
([decision 0044](decisions/0044-mobile-interface-in-tauri.md), accepted on
2026-12-11). The emulator's rounds show where the time goes and which transport is
cheaper; the phone's numbers are the ones that count.

Conditions:

- The computer: the desktop PC, an Intel Core i5-12400 (6 cores, 12 threads, 2.5 to
  4.4 GHz) with 32 GB, Windows 11.
- The emulator: AVD Medium Phone API 36 (Android 16, the `google_apis_playstore`
  x86_64 image, 6 virtual processors, 2 GB, 1080 × 2400 at 420 dpi, so 2.625 device
  pixels per CSS pixel), started headless on its own port:
  `emulator -avd Medium_Phone_API_36.0 -port 5560 -no-window -no-snapshot-save -no-boot-anim -gpu swiftshader_indirect -feature -Vulkan`.
- What that means: the emulator runs the x86_64 image under the Windows Hypervisor
  Platform (WHPX, "Windows Hypervisor Platform accelerator is operational" in its
  log), so the app's x86_64 code runs on the PC's cores at nearly their own
  speed; H.264 is decoded by `c2.goldfish.h264.decoder`, the emulator's virtual
  decoder, which decodes **on the PC** with FFmpeg (not a decoder inside Android;
  the emulator's own log shows libavcodec's `[h264 @ …]` messages);
  the engine uses its CPU renderer (the emulator's OpenGL ES 3.0 has no compute
  shaders); the web view (Android System WebView 158) draws, WebGL included, with
  SwiftShader **on the PC's processor**.
- The app: the release APK the script builds (optimised Rust), 20.5 MB installed.
  The preview area is 411 × 562 CSS px: frames are asked at 1080 × 1475 device
  pixels (the area's size, which decides) and at 540 × 738 (half).
- The script's two test videos (20 s, H.264 High with B-frames, a keyframe every
  2 s): `trial-1080p30.mp4` (1920 × 1080, a Mandelbrot zoom) and
  `trial-vertical-1080x1920.mp4` (stored lying with a rotation, as phones record).
- For each video and variant, three runs, each from a cold start, each with 150
  frames of playback and 30 jumps at each size; two frames asked ahead unless said.
  18 reports in the afternoon, plus one run checking the default transport after
  it changed. Five hours later, six more with the final build (see "With the final
  build" below).

**No criterion passed, in any run, at either size**, for both videos and the three
variants. At the preview area's size, the range over the three runs:

| Video (frame drawn) | Variant | fps (of 30) | On time | Interval p95 | Scrubbing p95 | Tauri cost p95, playback / scrubbing |
|---|---|---|---|---|---|---|
| 1080p (1080 × 606, 0.98 MB) | `invoke` | 14.3–15.3 | 0–2 % | 133–167 ms | 1143–1198 ms | 122–168 / 48–49 ms |
| | frame protocol | 16.8–22.2 | 0–2 % | 83–117 ms | 1003–1132 ms | 96–127 / 28–41 ms |
| | protocol, 3 ahead | 18.2–19.0 | 1–3 % | 117–133 ms | 1130–1225 ms | 164–197 / 30–52 ms |
| Vertical (828 × 1474, 1.83 MB) | `invoke` | 11.1–13.4 | 0–1 % | 117–183 ms | 848–915 ms | 173–217 / 60–92 ms |
| | frame protocol | 16.8–19.2 | 0–1 % | 100–117 ms | 732–782 ms | 92–106 / 43–49 ms |
| | protocol, 3 ahead | 14.8–17.0 | 1–2 % | 117–150 ms | 829–896 ms | 188–235 / 62–64 ms |

At half the preview area (shown for information):

| Video (frame drawn) | Variant | fps (of 30) | On time | Interval p95 | Scrubbing p95 | Tauri cost p95, playback / scrubbing |
|---|---|---|---|---|---|---|
| 1080p (540 × 302, 0.24 MB) | `invoke` | 19.4–22.5 | 1–4 % | 100–117 ms | 1095–1248 ms | 84–112 / 23–32 ms |
| | frame protocol | 22.8–30.0 | 2–85 % | 50–83 ms | 1010–1045 ms | 60–81 / 14–18 ms |
| | protocol, 3 ahead | 22.8–25.5 | 4–27 % | 83–100 ms | 1115–1163 ms | 94–114 / 17–22 ms |
| Vertical (414 × 738, 0.46 MB) | `invoke` | 16.9–22.6 | 0–17 % | 117–150 ms | 780–798 ms | 83–120 / 28–48 ms |
| | frame protocol | 23.6–29.2 | 5–32 % | 67–100 ms | 714–894 ms | 61–71 / 17–40 ms |
| | protocol, 3 ahead | 23.0–23.1 | 3–9 % | 83–100 ms | 780–881 ms | 101–110 / 22–27 ms |

Where the time goes at the preview area's size, with the frame protocol (medians, in
milliseconds, range over the three runs; `invoke`'s answer leg for comparison):

| Step | 1080p, playback | 1080p, scrubbing | Vertical, playback | Vertical, scrubbing |
|---|---|---|---|---|
| Engine (`rendering`) | 31–39 | 499–529 | 38–43 | 365–401 |
| Request leg | 2.4–2.9 | 2.1–2.5 | 2.0–2.3 | 2.0–2.2 |
| Answer leg | 47–55 | 18–19 | 58–66 | 30–32 |
| Answer leg with `invoke` | 59–66 | 22–24 | 77–95 | 36–43 |
| Upload and draw | 9.0–9.8 | 2.2–2.7 | 9.3–11.6 | 3.4–4.2 |
| Tauri cost | 64–72 | 23–24 | 70–83 | 37–40 |

What they say:

- **The path works**: every frame asked for arrived and was drawn, upright, with no
  failure in any run.
- **The engine alone misses on the emulator**: 31 to 72 ms per frame (median)
  during playback, 0.36 to 0.68 s per jump (decoding from the keyframe up to 2 s
  before, with the virtual decoder). That alone fails 30 fps at the preview size
  and the 150 ms scrubbing limit four times over, whatever the interface. It is
  the engine on the emulator, not on a phone.
- **Tauri's cost is the bytes.** A request reaches the back end in 2 to 5 ms
  (median). The frame coming back, alone (scrubbing, one at a time), costs about
  3 ms + 15 ms per MB with the frame protocol and 6 ms + 18 ms per MB with
  `invoke` (fitted on the medians of the four frame sizes; a third of that per MB
  in the quieter sitting of 2026-12-10, see "Review round"), so 18 to 32 ms for the
  preview area's frame. During playback it costs two to three times as much: two
  frames on their way, the page busy, and Java's garbage collector (wry copies
  each answer into a Java array for the web view, about 1 MB a frame; in the final
  build's runs logcat showed a collection about every second during playback, its
  pauses 1 to 36 ms, 5 ms median). Even half-size frames, alone, cost 14 to 40 ms
  (p95), against a 10 ms limit.
- **Uploading and drawing** (the WebGL fence) takes 2 to 5 ms alone and 5 to 15 ms
  (median) during playback, on SwiftShader, the page's other work included. The
  first measurements of this trial reported under a millisecond: that was only the
  WebGL calls returning (`drawCall`), before the GPU had done the work.
- **Variant 1, the frame protocol** (`-Transport protocol`): the answer leg alone
  is 3 to 10 ms shorter, playback faster (17 to 22 fps instead of 11 to 15 at the
  preview size, up to 30 at half), Tauri's cost (p95) a quarter to a half lower. It
  is now the default; `-Transport invoke` measures the other.
- **Variant 2, three frames ahead** (`-FramesAhead 3`, frame protocol): each
  transfer takes longer (answer leg 75 to 87 ms instead of 47 to 55 for the 1080p
  frame) and playback is no faster. That emulator's processor was already
  saturated (the engine, the web view and SwiftShader share it), so more frames in
  flight only made each one slower: this says nothing about a phone, where the
  depth can decide whether frames are on time (see "Pass criteria"). The script
  now measures 2, 3 and 4 ahead ("Review round" below).
- **Start**: 3.6 to 4.8 s from `am start` to the first frame drawn. The activity is
  displayed after 0.8 to 1.4 s. From the page's start, the videos are listed at 0.3
  to 0.8 s, the video is open at 1.2 to 1.8 s, the first frame's bytes arrive at 1.4
  to 3.1 s and it is drawn at 2.2 to 3.3 s. The engine's own part is small (logcat
  of the final build's runs: the preview thread ready in 0.07 to 0.22 s, the video
  opened in 0.23 to 0.46 s); most of the rest is the web view starting and
  SwiftShader compiling shaders (the first draw took up to 1.1 s after the bytes
  arrived).
- **Memory**: after a measurement, 214 to 255 MiB (total PSS): the app 129 to
  157 MiB, the web view's renderer 85 to 100 MiB.
- **Size**: the x86_64 APK is 20.5 MB installed (20,498,803 bytes); the arm64
  library alone is 18.1 MB.

**With the final build**: the committed code, frames through the frame protocol by
default, three cold-start runs per video, the same evening (6 reports). No criterion
was met either, and every step was slower than in the afternoon's frame protocol
runs, the engine included (1080p playback: engine 36 to 73 ms median instead of 31
to 39): the PC was busier (other programs ran beside the emulator) and the first two
runs came right after the emulator booted (the third came close to the afternoon's
numbers). At the preview area's size: 9.8 to 16.8 of 30 fps, at most 1.3 % of frames
on time, interval p95 133 to 200 ms, scrubbing p95 0.95 to 1.25 s, Tauri's cost p95
127 to 231 ms in playback and 45 to 107 ms in scrubbing. A frame alone (scrubbing)
cost about what it did in the afternoon: answer leg 20 to 22 ms (median) for the
0.98 MB frame (18 to 19 before), 35 to 42 ms for 1.83 MB (30 to 32). Start 4.0 to
5.3 s, memory 231 to 254 MiB. **The emulator's numbers move with the PC's load**:
compare variants measured in one sitting, and read a sitting's absolute numbers as
that sitting's, not the app's.

**Review round (2026-12-10).** A review of the trial questioned the pipeline depth,
the Tauri cost criterion and the renderer's settings; the harness changed (100
jumps instead of 30, `playbackAndScrubbingPassed`, 2, 3 and 4 frames ahead, the
device's heat) and the emulator measured again, in one sitting: the same PC and
emulator, freshly booted, **only this emulator running**, one warm-up measurement
first, no cool-down (the emulator does not heat: thermal status 0 and a fixed
30.1 °C throughout). In order: the 12-04 final build (two frames ahead, three runs
per video), the review's build at 2, 3 and 4 ahead (three runs each, the order
reversed every other run), the 12-04 build once more (the emulator had drifted
slower meanwhile, the engine included), then the review's build against the same
build with the earlier renderer settings, interleaved (three rounds, 30 jumps).
That last build is the committed one. At the preview area's size (range over the
runs):

| Video (frame drawn) | Build | Ahead | fps (of 30) | On time | Interval p95 | Scrubbing p95 | Tauri cost p95, playback / scrubbing | Engine, playback p50 | Round trip p50 |
|---|---|---|---|---|---|---|---|---|---|
| 1080p (1080 × 606, 0.98 MB) | 12-04 | 2 | 13.1–17.2 | 0 % | 67–117 ms | 898–1032 ms | 25–46 / 17–29 ms | 31–43 ms | 42–56 ms |
| | review | 2 | 11.5–15.0 | 0 % | 117–133 ms | 999–1015 ms | 56–70 / 24–28 ms | 33–51 ms | 47–72 ms |
| | review | 3 | 8.5–17.0 | 0–1 % | 83–167 ms | 966–1068 ms | 38–212 / 20–26 ms | 32–77 ms | 46–110 ms |
| | review | 4 | 9.5–11.8 | 0 % | 117–250 ms | 948–1249 ms | 77–107 / 21–38 ms | 43–50 ms | 70–85 ms |
| | committed | 2 | 11.9–14.5 | 0 % | 100–117 ms | 1032–1817 ms | 45–55 / 21–63 ms | 36–52 ms | 49–66 ms |
| Vertical (828 × 1474, 1.83 MB) | 12-04 | 2 | 15.2–17.8 | 0–1 % | 83–100 ms | 648–682 ms | 36–61 / 22–27 ms | 33–36 ms | 44–51 ms |
| | review | 2 | 12.2–12.9 | 0 % | 100–117 ms | 715–865 ms | 69–92 / 32–36 ms | 43–50 ms | 66–71 ms |
| | review | 3 | 11.0–14.8 | 0–1 % | 100–133 ms | 665–1679 ms | 73–83 / 28–134 ms | 39–49 ms | 60–69 ms |
| | review | 4 | 12.4–15.8 | 0 % | 83–150 ms | 666–1164 ms | 47–94 / 25–54 ms | 34–39 ms | 53–63 ms |
| | committed | 2 | 10.6–16.2 | 0–1 % | 83–167 ms | 765–881 ms | 47–94 / 29–45 ms | 33–63 ms | 52–92 ms |

- **Still no criterion met**, in any run, build or depth, at either size, and no
  run was smooth (half the size: 6.6 to 20.7 fps, at most 4 % of frames on time).
  83 to 99 % of the jumps took longer than 150 ms.
- **The engine is the limit on the emulator**: 31 to 77 ms per frame (median)
  during playback at the preview size, on one preview thread, against a 33 ms
  slot. Asking 3 or 4 frames ahead did not raise the frame rate (8.5 to 17.0 fps
  against 10.6 to 17.8 at 2): the round trip and the engine's own time grew with
  the frames in flight, since the engine, the web view and SwiftShader share the
  PC's processor. The depth stays 2 by default in the app; the phone run measures
  all three.
- **The transfer cost a third of 12-04's per byte**: a frame alone (scrubbing)
  came back in about 1.7 ms + 4.8 ms per MB (answer leg medians 2.7 to 2.9 ms for
  0.24 MB, 9.9 to 10.8 ms for 1.83 MB, the 12-04 build), against 3 ms + 15 ms per
  MB on 12-04, and about 2 to 3 ms + 5 to 6 ms per MB later in the sitting, as
  the emulator drifted. That is half of Windows' WebView2 on the same PC. The
  12-04 figures were those sittings' conditions, not a property of the web view.
  Tauri's cost (p95) still stayed above 10 ms in every run, 11 ms at the least (a
  half-size frame alone).
- **Renderer settings** (the review's suggestion): letting the web view drop the
  drawing buffer after each frame (`preserveDrawingBuffer: false`) and updating
  the textures with `texSubImage2D` made the upload and draw slower on
  SwiftShader, not faster: for the 1.83 MB frame, 11.5 to 14.2 ms (median) in
  playback and 5.0 to 7.4 ms alone, against 7.8 to 10.2 and 3.4 to 5.3 ms with the
  earlier settings, interleaved; the 0.98 MB frame about the same. Not kept; the
  phone report gives the upload and draw apart, to try it there if it weighs.
- **Start and size**: 2.8 to 6.0 s from `am start` to the first frame drawn, 226
  to 292 MiB after a measurement (total PSS), an installed APK of 20.5 MB
  (20,535,667 bytes).

**Windows, for comparison**: the same app and harness, built for the PC
(`npx tauri build --no-bundle` in `apps/mobile`, a release build) and run on the
same PC, three runs per video and transport, each started cold with a
`measure-request.json` in the folder named by `KADR_MOBILE_TRIAL_FOLDER` and its own
`WEBVIEW2_USER_DATA_FOLDER`: FFmpeg decoding, the GPU renderer on the RTX 4060 (Vulkan), WebView2 158,
a 412 × 606 CSS px preview area at 2 device pixels per CSS pixel. At the area's
size (824 × 1212):

| Video (frame drawn) | Transport | fps (of 30) | On time | Interval p95 | Scrubbing p95 | Tauri cost p95, playback / scrubbing | Engine, playback p50 |
|---|---|---|---|---|---|---|---|
| 1080p (824 × 462, 0.57 MB) | frame protocol | 30.0 | 100 % | 33.4–33.5 ms | 127–150 ms | 11.0–11.6 / 12.3–13.7 ms | 3.4–3.6 ms |
| | `invoke` | 30.0 | 100 % | 33.4–33.5 ms | 117–150 ms | 11.1–12.6 / 11.8–13.0 ms | 3.4–5.7 ms |
| Vertical (680 × 1212, 1.24 MB) | frame protocol | 30.0 | 100 % | 33.4–33.5 ms | 100–117 ms | 21.3–23.2 / 19.9–24.5 ms | 4.8–5.4 ms |
| | `invoke` | 30.0 | 100 % | 33.4–33.5 ms | 83–100 ms | 18.1–23.5 / 18.9–21.6 ms | 4.2–4.7 ms |

- Playback and scrubbing pass there: the harness does report a path that keeps up,
  and frames through the web view do not stop playback being smooth when the
  engine takes 3 to 6 ms a frame.
- **Tauri's cost fails even there** at the preview area's size: alone, a frame
  costs about 1.4 ms + 10 ms per MB with the frame protocol (1.5 ms + 9 ms per MB
  with `invoke`). The emulator's web view, on the same processor, cost 1.5 to 2
  times that per byte on 2026-12-04, and half of it on 2026-12-10 (see "Review
  round"). At half the size (412 × 230 and 340 × 606), 9 of the 12 runs passed
  every criterion (two jump series at 166 ms, one Tauri cost at 10.02 ms).
- The two transports cost about the same on Windows (WebView2's `invoke` is
  already one request): the frame protocol's gain is Android's.
- Start: 1.5 to 3.1 s from starting the program to the first frame drawn (the GPU
  renderer takes 1.4 s to start); `kadr-mobile.exe` uses 229 to 264 MiB (working
  set, WebView2's own processes not counted).

What the emulator can tell, and what it cannot:

- It can tell that the path works end to end, that Tauri's cost grows with the
  bytes (by how much moves threefold between sittings), which transport is
  cheaper, and the order of magnitude of memory and APK size.
- It cannot tell how many frames ahead a phone should ask for: on the emulator
  the engine, the web view and SwiftShader share the PC's processor, so playback
  is limited by the engine at every depth.
- It cannot tell the engine's time on a phone (hardware decoder, GPU renderer where
  Vulkan works), WebGL's upload and draw on a real GPU (nor which renderer
  settings suit it), the start time (SwiftShader
  compiles the web view's shaders on the processor), how fast a phone copies the
  bytes (its fastest cores are somewhat slower than the PC's, the others much
  slower, and it heats up), or a 90 or 120 Hz screen. Its IPC numbers were expected
  to be optimistic for a phone, but the owner's phone moved the bytes three times
  faster ("On a phone" below); its drawing and start numbers were pessimistic.

**On a phone (2026-12-10, late evening).** The run that decided
[decision 0044](decisions/0044-mobile-interface-in-tauri.md). Conditions:

- The owner's Samsung Galaxy S26 Ultra (SM-S948B), Android 17 (API 37), plugged
  into the desktop PC by USB; Android System WebView 158; a 1080 × 2340 screen at
  2.8125 device pixels per CSS pixel. The preview area is 384 × 439 CSS px, so
  frames are asked at 1080 × 1236 device pixels (the area's size, which decides)
  and at 540 × 618 (half).
- The release APK built for `arm64-v8a` by the script, 20.7 MB installed
  (20,683,126 bytes). The engine decoded through MediaCodec and rendered with its
  GPU renderer, on the phone's Adreno 840 through Vulkan (the report's
  `renderer`). Frames went through the frame protocol.
- The script's two videos, at 2, 3 and 4 frames ahead, each from a cold start, with
  150 frames of playback and 100 jumps at each size: **one run per video and depth**
  (6 measurements). The USB link kept dropping (see "Building and running it"),
  so the protocol's two other runs were left out. The six (each a different
  video and depth, not repeats) give the same overall verdict, and what decides
  it agrees closely: every frame on time in all six, scrubbing p95 370 to 390 ms.
  The step times vary more (see below).
- Rests between measurements: 30 s before the second (the cool-down), then 7 and
  2 minutes while the USB link came back, then 16 to 18 s before the last two.

At the preview area's size:

| Video (frame drawn) | Ahead | fps (of 30) | On time | Interval p95 | Scrubbing p95 | Tauri cost p95, playback / scrubbing | Engine p50, playback / per jump |
|---|---|---|---|---|---|---|---|
| 1080p (1080 × 606, 0.98 MB) | 2 | 30.0 | 100 % | 33.4 ms | 374 ms | 9.6 / 14.6 ms | 7.4 / 214 ms |
| | 3 | 30.0 | 100 % | 33.4 ms | 373 ms | 10.9 / 14.4 ms | 11.9 / 193 ms |
| | 4 | 30.0 | 100 % | 33.4 ms | 370 ms | 10.5 / 13.9 ms | 10.5 / 204 ms |
| Vertical (694 × 1236, 1.29 MB) | 2 | 30.0 | 100 % | 33.4 ms | 382 ms | 10.3 / 14.6 ms | 13.1 / 214 ms |
| | 3 | 30.0 | 100 % | 33.4 ms | 388 ms | 11.3 / 15.3 ms | 10.7 / 191 ms |
| | 4 | 30.0 | 100 % | 33.4 ms | 380 ms | 15.8 / 14.4 ms | 13.0 / 203 ms |

At half the preview area (1080p 540 × 302, 0.24 MB; vertical 346 × 618, 0.32 MB),
playback was the same (30.0 fps, every frame on time, interval p95 33.4 ms),
scrubbing p95 370 to 390 ms, and Tauri's cost p95 7.0 to 8.3 ms in playback and
12.5 to 13.8 ms in scrubbing.

- **Playback is smooth, at every depth**: every frame of every run shown in its
  slot, for both videos and at both sizes. At the preview size the engine takes 7
  to 13 ms per frame (median; p95 11 to 19 ms) and the round trip 11 to 17 ms
  (median); at half, 11 to 16 ms (p95 14 to 23 ms) and 14 to 19 ms. So two frames
  ahead are enough, with room to spare. The app keeps asking two.
- **Scrubbing misses, and the engine is the reason**: a jump takes 191 to 214 ms
  in the engine alone (median), 355 to 374 ms at p95, for 370 to 390 ms (p95) from
  request to frame displayed (both sizes). In every series about 70 of the 100
  jumps took longer than 150 ms, and in 63 to 66 of them the engine alone did;
  without any of Tauri's cost, only 1 to 5 more would have made it. That is decoding from the keyframe before (up to 2 s,
  60 frames, in these videos) through MediaCodec; Tauri adds 12 to 15 ms (p95) to
  a jump. No interface would bring it under 150 ms: the engine has to jump faster
  (proxies on the phone, see "What is left").
- **Moving the bytes is cheap**: a request reaches the back end in 0.6 to 1.4 ms
  (median) and a frame alone comes back in about 1.5 ms + 1.4 ms per MB (answer
  leg medians while scrubbing: 1.8 ms for 0.24 MB, 3.2 ms for 1.29 MB). That is a
  seventh of Windows' WebView2 per byte, and a third of the emulator's best
  sitting: the emulator was pessimistic there, not optimistic. The medians are
  about the same during playback, but its slowest transfers are not: with four
  frames in flight the vertical video's transfers (both legs) reached 9.9 ms at
  p95 and 22 ms at most, against 5.3 and 6.0 ms while scrubbing.
- **Tauri's cost is half transfer, half drawing in playback, and mostly drawing
  while scrubbing**: at the preview size the WebGL upload and draw takes 4.0 to
  5.4 ms (median) in playback, beside 3.6 to 4.4 ms for the transfer; while
  scrubbing it takes 3.6 to 7.8 ms (median), 58 to 74 % of the cost. Its p95
  stayed within the 10 ms limit in one run of six at the preview size (1080p, two
  ahead, 9.6 ms; 10.3 to 15.8 ms in the others) and in every run at half (7.0 to
  8.3 ms), and in none while scrubbing (12.5 to 15.3 ms). The highest, 15.8 ms
  (vertical, four ahead), came from slow transfers, not from drawing. If it ever
  weighs, look at both: the renderer settings the emulator could not judge (see
  "Review round"), and fewer frames in flight.
- **Start**: 0.38 to 0.71 s from `am start` to the first frame drawn (2.8 to 6.0 s
  on the emulator); the activity is displayed after 81 to 134 ms, and the first
  frame is drawn 0.21 to 0.46 s after the page starts.
- **Memory**: 560 to 585 MiB after a measurement (total PSS: the app 480 to
  499 MiB, the web view's renderer 71 to 92 MiB), about twice the emulator's. Not
  looked into yet; the GPU renderer and the hardware decoder's buffers, which the
  emulator's CPU path did not have, are the likely difference.
- **Heat**: no throttling: thermal status 0 (none) and the processor's frequency
  caps at their maximum before and after every measurement, the processor at 32.5
  to 35.2 °C and the skin at 32.1 to 33.5 °C (it charged over USB meanwhile). The
  last two measurements, started 16 to 18 s after the one before, began within the
  others' range and measured like them: on this phone, one-minute measurements
  need no cool-down. Longer use was not measured.
- One phone, and a recent high-end one: a mid-range phone (slower cores, another
  GPU) may play less smoothly. Measure one with the same command before the
  mobile editor ships.

**Proxies on the emulator (2026-12-11).** Phase 9e's comparison
([decision 0046](decisions/0046-all-keyframe-proxies-on-android.md)), on the
Android 16 emulator (`emulator-5560`, `-gpu swiftshader_indirect -feature -Vulkan`,
so the CPU renderer) with one other emulator running on the PC:
`run-android-trial.ps1 -Serial emulator-5560 -SkipBuild -CoolDownSeconds 0 -Runs 2`,
both videos, two frames ahead, with and without proxies, interleaved. The first run
warms the emulator up and is left out. Scrubbing p95, with the jumps over 150 ms in
brackets, and the engine's own time per jump (median):

| Video, frame size | Original | Proxy | Engine per jump, original / proxy |
|---|---|---|---|
| 1080p, preview area (1080 × 1475) | 1 148 ms (99/100) | 176 ms (36/100) | 564 / 89 ms |
| 1080p, half (540 × 738) | 1 181 ms (96/100) | 115 ms (0/100) | 603 / 57 ms |
| Vertical, preview area (1080 × 1485) | 1 031 ms (100/100) | 232 ms (57/100) | 509 / 83 ms |
| Vertical, half (540 × 743) | 1 130 ms (96/100) | 114 ms (0/100) | 537 / 53 ms |

- **Proxies cut scrubbing's p95 by 4 to 10 times** and pass at half the preview
  area. At the preview area's size the emulator's slow transfers (30 to 46 ms per
  frame, median) and drawing push it over: Tauri's cost there was 51 and 77 ms
  (p95), against 12 to 15 ms on the owner's phone. Measure the phone (the command
  below).
- Playback failed with and without proxies, as always on the emulator (9 to 17 fps).
  At the preview area's size the proxy played slower, at half faster: the CPU
  renderer enlarges a 720p proxy on a 1080p canvas (decision 0046, "To watch").
  The owner's phone draws with its GPU renderer.
- The engine alone (`preview_frame_times`, "Proxies" above, 1080p video at the
  trial's preview size): a jump took 554 ms from the original and 21 ms from the
  proxy (median; p95 884 and 25 ms), scrubbing 627 and 72 ms. Making the proxy took
  21 s for the 20 s video.

To measure the phone with and without proxies, in one sitting (two frames ahead,
the script's defaults), once the APK is installed ("Building and running it"):

```powershell
.\scripts\run-android-trial.ps1 -Serial <phone> -Abi arm64-v8a -SkipInstall
```

## Speech recognition

The automatic subtitles (`kadr_engine::automatic_subtitles`, whisper.cpp through
`kadr-speech`) are the engine's `speech` feature
([decision 0043](decisions/0043-speech-recognition-is-an-engine-feature.md)).
Android builds ask for it by name (`--features kadr-engine/speech`), and
whisper.cpp then builds with the NDK
([decision 0125](decisions/0125-whisper-cpp-built-for-android-with-the-ndk.md)):

- `whisper-rs-sys` runs CMake through the `cmake` crate, which reads
  `CMAKE_TOOLCHAIN_FILE_<Rust target>` and `CMAKE_GENERATOR_<Rust target>`
  (`aarch64_linux_android`, `x86_64_linux_android`) for that target only. They
  name `crates/kadr-speech/android/whisper.toolchain.cmake` and Ninja. The
  toolchain file takes the ABI from the Rust target, sets Android 9 and the
  shared C++ runtime, chooses the processor features (ARMv8.2 with the dot product
  and fp16 on phones, SSE4.2 on the emulator), removes MSVC's `/utf-8`, then
  includes the NDK's own `android.toolchain.cmake`.
- `scripts/android-speech-build-environment.ps1` sets those variables in a
  PowerShell session (see "Building" above). On Windows it uses the Ninja of the
  Android SDK's CMake package (`cmake\3.22.1`, installed with Android Studio).
  CI's Android job sets the toolchain variable itself.
- `bindgen` finds the NDK's headers through cargo-ndk
  (`BINDGEN_EXTRA_CLANG_ARGS_<target>`).
- On a Windows computer `whisper-rs-sys` asks to link `advapi32`, which Android
  lacks: `kadr-speech`'s build script gives it an empty library of that name.
- Cargo does not watch the toolchain file: after changing it, run
  `cargo clean -p whisper-rs-sys --target <triple>`.
- Programs that recognise speech load the NDK's `libc++_shared.so`: the device
  tests copy it beside the test programs, and `run-android-trial.ps1` copies it
  into the APK (`gen/android/app/src/main/jniLibs/<abi>`, ignored by Git), next
  to the app's own library, at every build. The app (`kadr-mobile`) always
  builds with speech recognition: building it for Android needs this section's
  CMake set-up, which the script makes (`Set-AndroidSpeechBuildEnvironment`). On
  a computer without the Android SDK's CMake package, Visual Studio's own
  CMake (the user variable `CMAKE`) and Ninja
  (`…\CommonExtensions\Microsoft\CMake\Ninja`, on the `PATH`) work too.
- On a phone whose cores are all older than ARMv8.2 (Cortex-A53 and A73),
  `SpeechRecognizer::load` refuses with `ProcessorTooOld` instead of crashing.

Models are never downloaded by the tests or the scripts: `run-android-tests.ps1`
copies one from the computer (see "Running the tests on the emulator or a
phone"), and the app asks the user before downloading one, as the desktop does
("Mobile editor" above).

### Speed on the emulator

`crates/kadr-engine/examples/transcription_speed.rs` decodes a spoken clip with
the platform's backend, repeats it to a minute, and times whisper.cpp with 1, 2,
4 and all the processor's threads, then prints the program's peak memory:

```powershell
. .\scripts\android-speech-build-environment.ps1
$saved = Set-AndroidSpeechBuildEnvironment
cargo ndk --target x86_64 --platform 28 build --release -p kadr-engine --example transcription_speed --no-default-features --features kadr-engine/mediacodec,kadr-engine/speech
Restore-AndroidSpeechBuildEnvironment $saved
adb push <target>\x86_64-linux-android\release\examples\transcription_speed /data/local/tmp/speech/
adb push <NDK sysroot>\usr\lib\x86_64-linux-android\libc++_shared.so /data/local/tmp/speech/
adb push tests\fixtures\speech\jfk.ogg "$env:LOCALAPPDATA\Kadr\speech-models\ggml-tiny-q5_1.bin" /data/local/tmp/speech/
adb shell "cd /data/local/tmp/speech && LD_LIBRARY_PATH=. ./transcription_speed jfk.ogg ggml-tiny-q5_1.bin"
```

For a phone, `--target arm64-v8a` and the `aarch64-linux-android` folders.

On 2026-12-11, on the API 36 emulator (x86_64, 4 cores, 2 GB; whisper.cpp built
for SSE4.2 only), the desktop PC also running another session's build and
emulator, two sittings with the tiny model (`ggml-tiny-q5_1.bin`, 32 MB, loaded
in 0.05 s), a minute of the spoken test clip in English:

| Threads | Per minute of speech | Faster than real time |
|---:|---:|---:|
| 1 | 31 to 32 s | 1.9 × |
| 2 | 17 to 19 s | 3.2 to 3.5 × |
| 4 | 13 s | 4.6 to 4.7 × |

The program's peak memory (resident, `VmHWM`) was 253 MB, the decoded sound
included. Both sittings gave the same 12 segments. Four threads, Kadr's default
there, gain less than two did: the emulator's cores share the PC with everything
else. None of this says how fast a phone is (its cores are ARM with the dot
product, big and little ones): measure the owner's phone before choosing the
model offered first and the thread count.

## What is left

- **HDR videos on a phone** (decision record 0072): the decoder is asked for 10 bits
  (P010) for videos tagged HLG, PQ or BT.2020, and for 8 when it refuses. The arithmetic
  is tested on the computer, and VP9 in 10 bits was checked on the emulator ("Colours, and
  the log line of each video" above); HEVC, what phones film in, could not be. On a phone,
  open a two-second video straight from its camera, read its log line, compare it in Kadr
  with the gallery, and time a frame; then run
  `scripts/run-android-tests.ps1 -Packages kadr-engine` (its `hdr_export` test reads
  the two HDR fixtures with MediaCodec).
- **The MediaCodec backend on older Android and on phones**: tested on the API 36
  emulator only. Exported sound writes the AAC priming frames at negative times (an
  edit list) from Android 11 on. Android 9 and 10's MP4 writer would **abort the
  whole app** on a negative time (`CHECK_GE` in `MPEG4Writer`, inside the app's
  process), so there the priming frames are left out (decision 0042, "Lessons");
  that path is tested on API 36 with the writer told to refuse negative times, but
  Android 9 and 10 themselves have not run it. Run the tests on an API 28 and an
  API 30 emulator or phone, and on a real phone (hardware codecs, vendor colour
  formats), the engine's included, with `-KeepExportsIn` to check the exports.
- **Export without re-encoding on phones** (decision record 0160): copied and encoded
  pictures in one file were checked on the API 36 emulator only, with Android's software
  encoders (H.264 and HEVC) and a video made on the computer. On a phone, check a file
  whose copied pictures come from its camera and whose others come from its hardware
  encoder, in the gallery and in the apps videos are shared to: a player has to follow a
  change of settings in the middle of the track. Android's own HEVC encoder makes only its
  first picture stand alone (the later keyframes are "clean random access" ones, NAL type
  21): if a phone's camera does the same, a clip cut after the start of such a video has
  nothing to copy, and is encoded.
- **Scrubbing on a phone with proxies**: the MediaCodec backend makes all-keyframe
  proxies and the trial uses them (decision 0046, "Proxies" above); on the emulator
  they cut scrubbing's p95 from 1.0 to 1.2 s to 0.11 to 0.23 s ("Proxies on the
  emulator" above). Measure the owner's phone with
  `.\scripts\run-android-trial.ps1 -Serial <phone> -Abi arm64-v8a -SkipInstall` (with and
  without proxies, in one sitting). If jumps from a proxy still miss 150 ms there,
  try MediaCodec's low-latency decoding and dropping the frames asked for while the
  decoder works, measured the same way. On the CPU renderer, also watch playback
  from a proxy on a 1080p canvas (decision 0046, "To watch").
- **Videos without sound** (the tracking debug video): the MediaCodec sink writes
  an empty AAC track, where the FFmpeg sink writes none. FFmpeg reads the file
  without an error, but the sink could leave the track out: its AAC encoder
  describes its output when it ends, so the track is added with no samples.
- **The GPU renderer on OpenGL ES 3.0** (phones without a usable Vulkan driver): it
  refuses such adapters, so they get the CPU renderer. Asking them for WebGL 2's
  limits (no compute shaders) opened the emulator's OpenGL ES, but every GPU
  comparison then failed (mean Y difference 50 to 95): find out on a real phone
  whether Kadr's shaders or the emulator's translator are at fault before allowing
  it. The GPU comparisons have not run on Android's Vulkan either (see above),
  though the trial's preview used the GPU renderer on the owner's phone (Adreno
  840, Vulkan): run the device tests there.
- **Automatic subtitles on the phone**: the engine recognises speech on Android
  (see "Speech recognition" above), measured on the emulator only. Measure the
  owner's phone with `transcription_speed` (tiny, then base and small if the
  owner agrees to download them), then confirm or change the model the app
  offers first (`PHONE_DEFAULT_MODEL`, the fast one for now) and choose the
  thread count (the engine always takes the processor's, at most 8). The app's
  sheet, the models in its own folder, `libc++_shared.so` in the APK and the
  cues on the touch timeline (moved, cut, deleted, their words changed) are
  done ("Mobile editor" above).
- **The end of a long MP3** (decision 0126, "Reading MP3 back on Android"): Kadr no
  longer jumps in an MP3, whose jumps came up to a fraction of a second away. It passes
  over the compressed frames before the range, without decoding them, and counts the
  samples, so every read is timed like one from the start. Time a read near the end of a
  long song on a phone; if it is slow, keep an index of the file's frames.
- **The Android app**: the interface stays in Tauri, frames through the web view
  ([decision 0044](decisions/0044-mobile-interface-in-tauri.md), accepted on
  2026-12-11 after the phone played every frame on time). The editor's first
  slice (`apps/mobile`, "Mobile editor" above: projects, the photo picker, the
  touch timeline, split, trim, delete, undo, an MP4 export) works on the
  emulator, and its second slice (decision 0049) gives playback its sound, in
  sync on the emulator, moves exports into the gallery, with a *Share*
  button, and tiles the timeline's clips with thumbnails. Its redesign (decisions
  0146, 0147, 0154 and 0155) is checked on the emulator. Next: the editor on
  the owner's phone (scrubbing with proxies, playback with its sound, an export
  with the hardware encoder, found in the gallery and shared), exports into the
  gallery checked on Android 9 (an API 28 emulator or phone), a tool that frees
  the space of videos no project uses any more, a release key.
  A mid-range phone should be measured too before it ships.
- **The licences inside the app**: before an APK is given to others, it must carry Kadr's
  licence and those of every library in it, with their copyright notices, and show them.
  [THIRD_PARTY_LICENSES.md](../THIRD_PARTY_LICENSES.md) is in the repository only.
- **Claude on the phone**: a local MCP server cannot be reached from the phone's
  Claude app. The options will be studied and presented to the owner later.
