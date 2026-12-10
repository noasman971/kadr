# 0102. The sound alone as M4A, WAV or MP3, and the picture at the playhead as PNG or JPEG

- Status: Accepted
- Date: 2026-12-10

## Context

Phase 8n exports the sound of the timeline alone (a podcast cut, a voice-over to
send for review) and the frame at the playhead as a still picture (a thumbnail,
a frame to share). Both must work in the desktop app, on Android and from
Claude's `export` tool.

Formats asked for: AAC in M4A and WAV everywhere, MP3 only when the FFmpeg build
has an MP3 encoder; PNG or JPEG at the export size.

## Options considered for the sound

1. **Every format through the media backend's encoders.** FFmpeg has AAC, MP3
   (libmp3lame, when built with it) and PCM; MediaCodec has AAC only.
2. **WAV in Rust, the compressed formats through the backend.** WAV is a
   44-byte header and 16-bit samples: writing it in Rust makes it identical on
   every platform and needs no encoder.

## Decision

- **Sound alone:** a new `SoundExportSink` (`MediaBackend::create_sound_export_sink`)
  receives the timeline's mixed sound in one-second pieces, as the video export
  mixes it, and `kadr-engine`'s `export_sound` writes it.
  - **WAV**: 16-bit stereo PCM at the project's sample rate, written in Rust
    (`kadr-media/src/wav_sink.rs`), by every backend.
  - **M4A**: AAC at 192 kbit/s. FFmpeg writes it with its `aac` encoder and the
    `ipod` muxer (FFmpeg's name for M4A); MediaCodec with the AAC encoder and
    MP4 writer of the video export, without a video track, its priming handled
    the same way (`aac_timing`).
  - **MP3**: 256 kbit/s with libmp3lame, **only when the FFmpeg build has it**,
    found by looking the encoder up once (`ExportCapabilities`, decision record
    0100). The owner's BtbN build has it. Android has no MP3 encoder:
    MP3 is refused there with the reason, and the app greys it out.
  - A timeline whose tracks are all muted, or that has no sound, is refused
    before anything is written (`ExportError::NoSound`).
- **Still picture:** `export_still_picture` draws the frame showing at the time
  asked (the one at or before it; past the end, the last frame) at the export
  size, with the same renderer as the video export, and writes it with the
  `image` crate: PNG (lossless), or JPEG at quality 92. The app uses the
  playhead; Claude gives `time_in_seconds`. It is one step, with no progress in
  between.
- All exports go through one entry point, `kadr_engine::export_file` with a
  `FileExport` (video, GIF, sound, picture), and one check before starting,
  `check_file_export`. Each writes a temporary `.exporting` file and renames it
  when finished, so a cancelled or failed export never leaves a half file.

## Consequences

- Sound files and pictures need no new dependency (`image` was already there).
- A WAV file is large (about 10 MB per minute at 44.1 kHz): the app's estimate
  says so before the export.
- On Android, M4A depends on the phone's AAC encoder, which every Android device
  has; the capabilities say so if one does not.
