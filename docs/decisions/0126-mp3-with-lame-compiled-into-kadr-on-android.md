# 0126. MP3 on Android with LAME compiled into Kadr

- Status: Accepted
- Date: 2026-12-11

## Context

Phase 8n exports the timeline's sound alone as M4A, WAV or MP3 (decision 0102).
The FFmpeg backend writes MP3 with FFmpeg's `libmp3lame` when the FFmpeg build has
it; the MediaCodec backend refused MP3, because Android has no MP3 encoder (it
decodes MP3, it does not write it), and the app greyed it out. The owner asked for
MP3 on the phone too.

The encoder must build for Android with the NDK from Windows, Linux and macOS
computers (the owner's PCs, CI), be free software compatible with Kadr's
GPL-3.0-or-later, and write files every player reads, with the exact length.

## Options considered

1. **LAME through `mp3lame-encoder` and `mp3lame-sys`** (0.3 and 0.2): LAME is the
   reference MP3 encoder, the one inside FFmpeg's `libmp3lame`. `mp3lame-sys` ships
   LAME's C source (4.0, 1.4 MB) and compiles it with the `cc` crate, which
   cargo-ndk already points at the NDK's clang: no CMake, no `bindgen` (its bindings
   are written once), nothing to install. `mp3lame-encoder` is a safe wrapper (no
   `unsafe` in Kadr). LAME is LGPL-2.0-or-later and the crates LGPL-3.0, both of
   which a GPL-3.0-or-later program may include.
2. **`shine`** (a fixed-point MP3 encoder, LGPL), in C or its Rust port
   (`shine-rs`): small and fast on processors without floating point, but clearly
   worse sound than LAME at the same bit rate, and the Rust port is young.
3. **A pure-Rust encoder** (`rusty_mp3`, `sori-mp3`, `chelys-mp3`…): no C at all,
   but each is recent, little used and checked against nothing Kadr can trust; an
   encoder bug is heard by every listener.
4. **FFmpeg on Android** for this one format: brings back everything decision 0040
   left out (FFmpeg's build for the NDK, its size, its licence options) for one
   encoder.
5. **Keep refusing MP3 on Android**: M4A plays everywhere MP3 does today, but the
   owner asked for MP3, and some podcast and radio tools still want it.

## Decision

Option 1.

- `kadr-media` has a `lame` feature (`mp3lame-encoder`), which the `mediacodec`
  feature turns on. `lame_mp3_sink.rs` writes the file, as `wav_sink.rs` writes WAV:
  - **256 kbit/s constant bit rate**, joint stereo, LAME's quality 2 (its "high
    quality"; FFmpeg's `libmp3lame` uses 3): the same file as the desktop's MP3
    (decision 0102), so the app's size estimate stays right.
  - **LAME's Info tag** in the first frame (LAME writes a placeholder while
    encoding, filled at the end): players read the exact length, and LAME's delay
    and padding, from it, as from FFmpeg's MP3 files.
  - Sample rates: the project's rate when MP3 has it (8 to 48 kHz); 88.2 and
    176.4 kHz are written at 44.1 kHz and 96 and 192 kHz at 48 kHz, resampled by
    LAME. Below 32 kHz MP3 allows at most 160 kbit/s, which is used there.
  - The encoder is reported as `lame`.
- The MediaCodec backend's `ExportCapabilities` list MP3 always: nothing has to be
  measured, LAME is in the program.
- The FFmpeg backend does not change: it keeps `libmp3lame`.

## Consequences

- MP3 export on every Android phone, through `kadr_engine::export_file` as on the
  computer; the app stops greying it out once its export screen offers the format.
- LAME's C source is compiled into the Android library (about 300 KB of code). The
  desktop does not compile it (the FFmpeg backend has no `lame` feature).
- **The desktop when FFmpeg has no `libmp3lame`** (some Linux distributions'
  FFmpeg, a custom build): today MP3 is refused there with the reason. Turning on
  `lame` for the FFmpeg backend too, and using it only when `libmp3lame` is missing,
  would give MP3 everywhere with the same encoder and settings. It is proposed, not
  done: the owner's computers and CI's FFmpeg builds all have `libmp3lame`, so no
  user of Kadr is known to lack it, and it would add a second MP3 path to test on
  the desktop. To do when a supported platform's FFmpeg lacks it.
- LAME's licence (LGPL) asks that users can replace the library. Kadr is
  GPL-3.0-or-later and its whole source is published, which already allows it.

## Reading MP3 back on Android

Checking the exports on the emulator found that Android read MP3 files (Kadr's,
and any MP3 a user imports) late, while FFmpeg on the computer read the same file
exactly (4.000 s, beeps on the whole seconds):

- The extractor reads the LAME tag (`encoder-delay` 576, `encoder-padding` 1 344
  at 48 kHz) but reports a duration that counts every frame: 40 ms too long. The
  MediaCodec backend now takes the delay and padding off
  (`mp3_sound_end_in_microseconds`).
- The decoder leaves out its own delay (529 samples), and Android's media
  framework the tagged delay and padding. To cut the padding at the end it holds
  that many samples back, so the times on the decoder's buffers run ahead of their
  sound: 37 ms on the first one, then 40 ms, and the first buffer is 145 samples
  shorter than the gap to the next stamp. The sound itself always starts with the
  first frame given to the decoder, at that frame's time. MP3 sound is therefore
  timed by counting samples from that frame (`audio_segment.rs`); a read from the
  start of a file is exact.
- **Reading from the middle** (2026-12-22). After a jump, Android's MP3 extractor
  reports the time it was asked for, not the time of the frame it landed on (the Xing
  table of contents and the search for the next frame header place it approximately):
  on a 4-second file, a read from 0.95 s came 26 ms early. Kadr no longer jumps in an
  MP3: it passes over the compressed frames before the range, without decoding them
  (`pass_mp3_frames_before`), then counts samples as it does from the start. Every read
  is timed by the same count. An index of the file's frames, kept by Kadr, would save
  passing over them; it is only worth it if a read near the end of a long file proves
  slow on a phone, which has not been measured.
