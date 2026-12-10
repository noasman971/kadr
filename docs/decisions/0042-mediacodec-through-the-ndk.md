# 0042. MediaCodec through the NDK media API, with the `ndk` crate

- Status: Accepted
- Date: 2026-11-26

## Context

On Android, Kadr cannot use FFmpeg (decision 0040) and must use the phone's own
codecs, which Android exposes through `MediaCodec` (decoders and encoders, hardware
ones included), `MediaExtractor` (reading MP4, MKV, WebM, 3GP…) and `MediaMuxer`
(writing MP4). Kadr's engine is Rust and runs in the app's process, so it should call
them without going through Java.

The `MediaBackend` traits (decision 0005) must keep the same guarantees as on
desktop: the exact frame at any time, sound of the exact requested length at any
speed with its pitch kept, H.264 + AAC MP4 files in BT.709.

## Options considered

1. **Java `MediaCodec` through JNI** (`jni` crate). The most complete API (including
   `Image` planes), but every frame crosses JNI, the engine needs a Java VM and an
   `Activity` context, and tests cannot run as plain programs in `adb shell`.
2. **The NDK media API (`libmediandk`) through the `ndk` crate** (rust-mobile, MIT or
   Apache-2.0). C functions callable from any thread, no Java needed, test programs
   run in `adb shell`. The crate wraps `AMediaCodec` and `AMediaFormat` safely, but
   not `AMediaExtractor` nor `AMediaMuxer`, which need a little `unsafe` FFI (through
   `ndk-sys`, the crate's raw bindings).
3. **FFmpeg built for Android, with its `mediacodec` hardware wrappers.** One backend
   for every platform, but FFmpeg must be cross-built for each ABI and shipped in the
   APK (tens of MB), and its MediaCodec support goes through JNI anyway.

## Decision

Option 2, in `kadr-media`'s **`mediacodec` feature** (module `src/mediacodec/`):

- `ndk` 0.9 with its `media` and `api-level-28` features (decision 0041), default
  features off; `ndk-sys` 0.6 with `media`. Both are Android-only dependencies
  (`[target.'cfg(target_os = "android")'.dependencies]`).
- **`unsafe` stays in two small files**, `extractor.rs` and `muxer.rs`, which opt out
  of the workspace's `unsafe_code = "deny"` with `#![allow(unsafe_code)]` and a module
  comment. Each `unsafe` block has a `// SAFETY:` comment. They wrap the C objects in
  types that own them (deleted once, in `Drop`) and keep the file descriptor they read
  or write open as long as they live. Everything else uses the `ndk` crate's safe API.
- Codecs run in **byte-buffer mode** (no `Surface`): decoded pictures are copied out of
  the decoder's buffer in its own layout, described by the format's `image-data`
  (`MediaImage2`) entry, or by `color-format`, `stride` and `slice-height` for the
  planar and semi-planar layouts. Encoders are asked for "flexible YUV 4:2:0", which
  every Android encoder must accept, and describe their layout back the same way.
- What FFmpeg's filters do on desktop is written in Rust and tested on the
  development machine: down-mixing to stereo, **windowed-sinc resampling**, and
  pitch-keeping speed changes with **WSOLA** (classic DSP algorithms, small, no
  dependency). Still pictures (PNG, JPEG, WebP) are decoded by the `image` crate's
  pure-Rust decoders, since `MediaExtractor` reads no pictures.
- `VideoEncoderPreference::HardwareFirst` takes the encoder Android prefers for
  H.264 (the hardware one on phones), then Android's software encoders;
  `SoftwareOnly` takes only the software ones (`c2.android.avc.encoder`, then
  `OMX.google.h264.encoder`).

## Consequences

- No Java and no JNI in the engine: the Android app will only have to load the Rust
  library. Test programs run in `adb shell` on a phone or the emulator
  (`scripts/run-android-tests.ps1`).
- Copying pictures out of the decoder costs one memory copy per decoded frame
  (about 1 ms for 1080p). Zero-copy decoding into a GPU texture (`AImageReader` +
  `AHardwareBuffer` + Vulkan import) is possible later, like option 4 of decision 0006.
- A decoder whose layout is neither described by `image-data` nor a standard planar
  or semi-planar format (some old Qualcomm tiled formats) is refused with a clear
  error naming its colour format. Reading through `AImageReader` would cover it.
- The `ndk` crate panics in a few "impossible" cases (a null buffer for an index
  Android just returned, a failure while deleting a codec). Kadr does not catch them.
- `EncodingSpeed` changes nothing on Android yet: phone encoders have no portable
  speed / quality setting.

## Lessons from the first runs on the emulator (phase 9b)

The backend was first run on the Android 16 emulator (API 36, x86_64). What it
taught, kept here because each point is easy to undo by mistake:

- **Codec 2 encoders describe flexible YUV input differently.** Asked for flexible
  YUV, they give no `image-data` for their input buffers: the byte-buffer layout is
  named in `android._color-format` (planar I420 on the emulator), with `stride` and
  `slice-height`. Without reading it every H.264 encoder was refused.
- **AAC encoder delay.** Android's AAC encoder (Fraunhofer FDK) starts with 2048
  samples of priming, does not report it, and stamps each frame with the time of
  the sound it starts reading: exported sound played 43 ms late. The sink stamps
  frame `n` at `n × 1024 − 2048` samples itself (`aac_timing.rs`), asking for
  Android's own encoder by name first. The negative times of the priming frames
  become an MP4 edit list, which the extractor reports as `encoder-delay` and the
  decoder skips, as with FFmpeg's files. **Only on Android 11 (API 30) and later**:
  before, `MPEG4Writer::setStartTimestampUs` checks `CHECK_GE(timeUs, 0)`, and
  `AMediaMuxer` runs the writer inside the app's process, so a track starting
  before zero would abort the whole app mid-export, with no error to show (Java's
  `MediaMuxer` refused negative times then). On Android 9 and 10 the sink leaves
  the two priming frames out and writes the first frame of real sound at zero: the
  sound stays in time, and its first 21 ms are decoded without the frame before
  them. The muxer reads the API level from `ro.build.version.sdk`
  (`android_get_device_api_level` is a function only from API 29) and refuses a
  negative time with an error where the writer would abort. Checked on API 36,
  and on API 36 with the writer told to refuse negative times; not run on API 28
  to 30 yet.
- **Samples before zero.** An edit list moves the first samples before zero (that
  priming, or B-frames). `AMediaExtractor_getSampleTime` is then negative for real
  samples: the end of a track is told by `getSampleTrackIndex`, and negative times
  go to `AMediaCodec_queueInputBuffer` as their two's complement (it takes the time
  unsigned, MediaCodec keeps it signed).
- **Durations.** Android's MP4 writer counts the priming in the track duration it
  writes (4.064 s for 4 s of sound), and the extractor reports it. When a sound has
  an `encoder-delay`, probing reads its end from its last samples.
- **Frame rates.** The first samples of a video with B-frames, in decoding order,
  are not a run of consecutive shown frames: the rate is measured from the gaps
  of about one frame only (a desktop-made 30 fps file measured 29.016 fps before).
- **After a jump, the AAC decoder drops `encoder-delay` samples again** (real sound
  this time). The 100 ms margin decoded around every range covers it at 44.1 and
  48 kHz only: Android's encoder delay lasts 128 ms at 16 kHz, FFmpeg's 128 ms at
  8 kHz, and a 16 kHz range starting on a beep lost its first 25 ms to silence.
  Reading now starts the track's delay earlier than the margin
  (`media_time::decoding_start_in_microseconds`), whatever the rate.
- Rotation (`rotation-degrees`, decision 0070): 90 is a quarter turn clockwise to
  show the picture upright, 270 counter-clockwise; half turns and square pictures
  are left as stored, like the FFmpeg backend.
- **Never flush a decoder before its first output** (found when the engine's
  tests first ran on the emulator, decision 0045). `AMediaCodec_flush` right after
  `start`, before the decoder has given a picture or its format, makes it forget
  the set-up it was configured with (H.264's SPS and PPS, Android's `MediaCodec`
  documentation says so too): it then gave pictures in flexible YUV with no
  layout ("colour format 0x7f420888"). Every video whose first frame asked for was
  not the first one failed: the preview at the playhead, a blur from its
  selection, a thumbnail. The video source now only moves the extractor for such
  a jump, or starts the decoder again if samples were given to it.
- **The sound must not outlast the pictures.** The AAC encoder pads the last
  frame to 1 024 samples and Android's MP4 writer writes it whole, with no way to
  mark the padding: an export lasted up to one frame longer than its pictures
  (2.005 s for 2 s at 48 kHz, 2.020 s at 44.1 kHz), and clips made of such files,
  put end to end, held their last picture that long. The sink now leaves out the
  sound's partial last frame when it would end after the pictures
  (`aac_timing::final_samples_to_encode`): the file lasts exactly as long as its
  pictures, as FFmpeg's do, and loses at most 1 023 samples (21 ms at 48 kHz) of
  sound at its very end.
- Speed on the emulator: 1080p H.264 is encoded at 106 frames per second
  (`c2.android.avc.encoder`, software) and decoded and converted at 153 frames per
  second, so feeding the decoder one sample at a time is not a bottleneck there.
