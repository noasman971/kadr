# 0086. Loudness: EBU R128 measured in Rust, normalising scales each clip's volume

- Status: Accepted
- Date: 2026-12-10

## Context

Phase 8k asks to measure how loud clips sound and to bring them to a target,
such as −14 LUFS for YouTube, Spotify and TikTok. Platforms measure integrated
loudness as defined by ITU-R BS.1770 and EBU R128; a peak or RMS level does not
match what they do. The measure must work on Android, where Kadr has no FFmpeg
(decision 0040), so FFmpeg's `ebur128` filter cannot be the measure.

Normalising must be one undo step, for one clip or for every clip, from the app
and from Claude, and must not change the sound in any other way than its level.

## Options considered

1. **FFmpeg's `ebur128` / `loudnorm` filters.** Accurate, but desktop only, and
   `loudnorm` rewrites the sound (dynamic compression) rather than setting a level.
2. **Measure in Rust** (BS.1770-4: K-weighting, 400 ms blocks every 100 ms,
   absolute gate at −70 LUFS, relative gate 10 LU below), on the sound the
   media backend already decodes, through the mixer's own clip gain.
3. **Normalise the mix** (the exported file as a whole) instead of each clip.
   That is what a mastering tool does, but Kadr has no master volume to set, and
   a mix normalised as a whole still has a quiet voice next to loud music.

## Decision

- Option 2: `kadr-engine/src/loudness.rs`. The K-weighting filters' coefficients
  are derived for the decoded sample rate (the standard gives them at 48 kHz;
  tests check them and the EBU Tech 3341 cases). Clips are decoded at 48 kHz in
  pieces of 30 s, through `clip_gain`, so the measure is the clip **as heard**:
  with its volume (keyframes included) and its fades, but not its track's mute.
  Sounds shorter than one block (0.4 s) or silent have no loudness (`None`).
- **Each clip is normalised on its own** to the target (option 3 rejected): the
  volume curve is multiplied by `10^((target − measured) / 20)`, keeping its
  shape (`ScaleClipVolume`). The factor stops where the curve's loudest point
  reaches the maximum volume (4, +12 dB); the answer then says the clip stayed
  quieter than the target. Silent clips are left alone.
- Targets from −40 to −5 LUFS, −14 by default.
- All corrections are one undo step (`EditSession::execute_all`).
- The desktop app measures a snapshot of the project in the background, then
  applies the volumes only if the same opening of the project is open and each
  measured clip and its file are unchanged (`loudness_jobs.rs`); a newer measure
  or closing the project stops the running one. Claude's `measure_loudness` and
  `normalize_loudness` run in the tool call.

## Consequences

- The same measure on desktop and Android, and in tests without FFmpeg.
- After normalising every clip, speech, music and effects all sound as loud as
  each other: music meant to sit under a voice must be lowered afterwards. The
  tool description and the inspector's hint say so.
- The exported file's loudness matches the target within about 0.5 LU when one
  clip plays at a time (`sound_basics_export.rs`); overlapping clips add up.
  A mix-level normaliser (a master gain) could come later on top of this measure.
- Measuring decodes all the sound of the clips: about real time divided by 50 on
  the owner's laptop, so the app shows progress and can stop.
