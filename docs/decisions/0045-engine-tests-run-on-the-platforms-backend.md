# 0045. The engine's tests run with the platform's media backend

- Status: Accepted
- Date: 2026-12-10

## Context

`kadr-engine`'s integration tests are the proof that an edit is exported right:
exact frames after cuts and speed changes, sound in sync, text, transitions, the
tracked blur found and drawn where the face is, the preview and the media overview,
a phone's rotation. Decision 0040 made them always use FFmpeg, through a
dev-dependency on `kadr-media` with its `ffmpeg` feature, and Android builds checked
the engine library alone (`--lib`). FFmpeg does not build for Android, so none of
these tests had ever run on a phone: the MediaCodec backend was proved by
`kadr-media`'s own round trips, never under the engine.

The tests write their own videos (barcodes, beeps, synthetic scenes with a known
object or a known camera shake) through the `MediaBackend` traits, and read the
exported files back the same way. Only their type names the backend:
`FfmpegBackend::new()`.

## Options considered

1. **The backend chosen per target in one test helper.** The dev-dependency on
   `kadr-media` with `ffmpeg` becomes target-specific
   (`[target.'cfg(not(target_os = "android"))'.dev-dependencies]`), and
   `tests/support/mod.rs` gives `TestMediaBackend` / `test_media_backend()`:
   FFmpeg on the development machine, MediaCodec on Android (with the engine's
   `mediacodec` feature). The same tests, the same checks, on both. Desktop runs
   are unchanged, whatever features the engine is built with.
2. **Tests take the engine's own `create_platform_media_backend()`.** No
   dev-dependency at all, but the tests' backend would follow the engine's features:
   `cargo test -p kadr-engine --no-default-features` on the desktop (CI's Linux
   job lints exactly that build) would have no backend at all, and tests that need
   the concrete type (generic helpers) would turn into `Box<dyn MediaBackend>`.
3. **A second set of engine tests for Android only.** Free to differ, but every
   check written twice, and the two sets drift apart.
4. **Tests in an Android app (instrumented tests, an APK).** Closest to the real
   app, but needs Gradle and a Java harness, while Rust test programs already run in
   `adb shell` (decision 0042).

## Decision

Option 1.

- `crates/kadr-engine/tests/support/mod.rs` names the backend. A test file asks
  for it with `mod support;` and never names `FfmpegBackend` or
  `MediaCodecBackend` itself. Building the tests for Android without the
  `mediacodec` feature stops with a `compile_error!` saying which flags to use.
- Tests that need what only FFmpeg does are desktop only:
  - `proxies.rs` (the whole file) and the proxy test of `phone_rotation.rs`
    (`#[cfg(not(target_os = "android"))]`): the MediaCodec backend made no
    proxies yet. Since decision 0046 (2026-12-11) it does, and both run on
    Android too, checking the phone's proxy format there;
  - `automatic_subtitles.rs` keeps `required-features = ["speech"]` (decision
    0043): no speech recognition on Android yet.
- Every other engine test runs on Android. The tests write their videos on the
  device with its own encoders: nothing is copied from the computer, and the
  files the engine reads are the files a phone makes. `kadr-media`'s round trip
  keeps checking a desktop-made video (B-frames, AAC delay).
- What differs between the backends is checked through the helper too: an export
  report names the platform's software encoder (`is_software_h264_encoder`: x264,
  or Android's `c2.android.avc.encoder`).
- `scripts/run-android-tests.ps1` builds and runs `kadr-engine`'s tests with the
  other crates' (`--features kadr-engine/mediacodec`). With `-KeepExportsIn`, the
  tests that export a cut edit with music, a tracked blur, the tracking debug
  video and a phone video copy them (`keep_export_for_inspection`,
  `KADR_KEEP_TEST_EXPORTS`) and the script brings them back, to check them on the
  computer with FFmpeg, a decoder independent of the phone's.
- The MediaCodec backend gains `describe_video_stream`, which the engine needs to
  turn an old project's sideways video upright when it opens
  (`turn_sideways_media_upright`, decision 0070), and which its test found missing.

## Consequences

- The engine's export, blur, preview and rotation tests prove the MediaCodec
  backend under the engine, on the emulator and on a phone, with the device's real
  codecs.
- A new engine test file uses `mod support;` and `test_media_backend()`. A test
  that needs an FFmpeg-only feature says so with
  `#[cfg(not(target_os = "android"))]` and a comment, or the Android run fails.
- CI's Android job builds and lints the engine's tests for Android; it does not run
  them (no emulator in CI, docs/android.md).
- The emulator encodes with Google's software codecs: a phone's hardware encoder
  may differ (B-frames, colour layouts). Run the script on a phone before relying
  on a result.
