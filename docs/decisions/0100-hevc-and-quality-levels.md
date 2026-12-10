# 0100. HEVC beside H.264, named quality levels and a custom bit rate, and what can be written measured once

- Status: Accepted
- Date: 2026-12-10

## Context

Until phase 8n, every video Kadr exported was H.264 + AAC in MP4, at "High" or
"Fast" quality. Phase 8n adds HEVC (H.265), a real quality choice with a custom
bit rate, and an estimated file size that follows it, in the desktop app, on
Android and in Claude's `export` tool.

HEVC is not available everywhere:

- hardware encoders (NVIDIA NVENC, Intel Quick Sync, AMD AMF, Apple
  VideoToolbox) exist only on some graphics cards, and only start when the
  driver allows it;
- the software encoder, libx265, is only in some FFmpeg builds, and it is slow:
  on the desktop PC, 10 s of 1080p took 4 s with x264 "medium", 137 s with x265
  "superfast" and 212 s with x265 "fast";
- on Android, a phone may have a hardware HEVC encoder; Android's own software
  one (`c2.android.hevc.encoder`) exists from Android 10.

An encoder only says whether it works by starting: being listed by FFmpeg or
Android is not enough (a QSV encoder is listed on an NVIDIA computer).

## Options considered

1. **Offer HEVC everywhere and fail during the export** when nothing starts.
   Simple, but the user learns it after waiting, and Claude cannot tell the user
   beforehand.
2. **Read the encoder lists** (FFmpeg's, Android's `MediaCodecList`) and offer
   what is listed. Fast, but wrong: listed encoders often do not start.
3. **Start each encoder once** on a small picture (1280 × 720, 30 fps) and keep
   the answer for the program's life (`MediaBackend::export_capabilities`).
   Takes a fraction of a second once; the answer is true.

For quality:

1. Keep "High" and "Fast". Says nothing about size; no way to hit a size.
2. **Named levels plus a custom bit rate.** Levels are a bit rate per pixel and
   frame (so they scale with size and frame rate), or a constant quality (CRF)
   for the software encoders that have one; a custom bit rate drives every
   encoder by bit rate.

## Decision

- **Codecs:** `VideoCodec::H264` (default, plays everywhere) and
  `VideoCodec::Hevc`. FFmpeg tries `hevc_nvenc`, `hevc_qsv`, `hevc_amf`,
  `hevc_videotoolbox`, then libx265; MediaCodec the encoder Android prefers for
  `video/hevc`, then `c2.android.hevc.encoder`. HEVC streams are tagged `hvc1`
  in MP4 (FFmpeg writes `hev1`, which Apple's players refuse; `stream_tag.rs`
  sets the tag with one `unsafe` write, as `ffmpeg-next` has no safe way).
- **libx265 runs at "superfast"** ("ultrafast" for drafts), with its log
  silenced; hardware HEVC comes first. x265's slower presets cost minutes per
  minute of video for a few percent of size.
- **What can be written is measured once** (option 3), per backend:
  `ExportCapabilities` lists the encoders of each codec that started, the
  software one apart, and the sound-only formats (decision record 0102). It
  answers "why not" in plain words (`video_unavailability_reason`,
  `sound_unavailability_reason`): no hardware encoder works and the FFmpeg build
  has no libx265, or hardware encoding is off and there is no software encoder.
  The engine checks it before an export starts (`check_file_export`), so the app
  and Claude's tool refuse at once with that reason; the app greys the choice out
  with the reason as its tooltip, and Claude's `get_export_formats` lists it.
- **Quality:** `VideoQuality::{Smaller, Recommended, Higher, CustomBitRate}`.
  H.264's levels are 0.05, 0.1 and 0.2 bits per pixel and frame (about 3, 6 and
  12 Mbit/s for 1080p at 30 fps), never below 0.5 Mbit/s; HEVC spends 0.6 of
  H.264's bits. libx264 uses CRF 26, 20 and 17, libx265 31, 25 and 22, plus 3 for
  drafts. A custom bit rate goes from 0.1 to 200 Mbit/s, with peaks up to 1.5
  times it over a 2-second window. "Draft" is the recommended level encoded
  fast. Claude's tool still takes the old names "balanced" and "fast" (aliases of
  "recommended" and "draft").
- **The estimate** in the app uses the same bit rates (and the sound's), so it
  follows the codec, the level and the custom rate. For CRF encoders it is an
  estimate of the average, not a promise.

## Consequences

- The first export (or the first look at the formats) pays the encoder probe
  once (a fraction of a second on the desktop PC). It runs on a worker thread in
  the app.
- A machine whose graphics driver changes while Kadr runs keeps the old answer
  until Kadr restarts.
- An HEVC export with libx265 is slow; the app says so under the choice when only
  software HEVC works here.
- New codecs (AV1) go into `VideoCodec::ALL` and get probed the same way.
