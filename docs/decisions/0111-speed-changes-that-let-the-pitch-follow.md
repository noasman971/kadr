# 0111. Speed changes that let the pitch follow: a choice on the clip, stretched in Rust

- Status: Accepted
- Date: 2026-12-10

## Context

Until phase 8p, a clip played faster or slower always kept its pitch (FFmpeg's
`atempo` on the computer, WSOLA on Android). Editors also offer the other
sound, the tape's: faster is higher, slower is lower, which suits effects and
music. The choice must sound the same in the preview, the export and on
Android. Phase 8q (reverse, speed curves) changes speeds at the same time.

## Options considered

1. **FFmpeg's `asetrate` + `aresample`** in the decoding graph. Not on Android.
2. **A new speed kind** (an enum instead of the multiplier). Every speed user
   (8q's curves included) would have to change.
3. **A flag beside the speed** (`MediaSegment::keeps_pitch`), the stretching
   done in Rust on the decoded sound.

## Decision

Option 3.

- `MediaSegment::keeps_pitch: bool`, true by default and for every older file
  (format 12 migration). `SetSpeedKeepsPitch` changes it in one undo step;
  `SetClipSpeed` leaves it alone, so the choice survives speed changes.
- When the pitch follows the speed, `ClipSoundRecipe` decodes the clip's source
  range **at normal speed**, then squeezes or stretches it to the clip's exact
  length with the windowed-sinc resampler
  (`resampling::resample_to_length`), before the sound effects. The clip's
  length on the timeline does not change.
- The flag only matters for a clip with sound at **one** speed other than 1
  (`MediaSegment::pitch_follows_speed`). Along a speed curve (decision 0115)
  the sound always keeps its pitch: following a changing speed like a tape
  would need a resampler whose ratio changes sample by sample, left for later.
  The flag stays on the clip and applies again once it plays at one speed.
- A clip played backwards (decision 0116) has its decoded sound reversed first,
  then resampled when its pitch follows its speed.
- `get_clip` and Claude's `set_clip_speed` (`keeps_pitch`) show and change it;
  the desktop's speed section has a "Keep the pitch" switch, shown at one
  speed only.

## Consequences

- Same sound everywhere. 8q's reverse and speed curves joined the same recipe
  when the two phases merged: decode, reverse, then stretch along the curve
  (pitch kept) or resample like a tape, then the effects.
- A clip whose pitch follows its speed goes through the processed path (whole
  sound, kept by recipe, decision 0110).
