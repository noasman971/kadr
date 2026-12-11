# 0115. Speed curves: speed keyframes in curve time, the file's moment as their exact integral, later clips kept in place

- Status: Accepted
- Date: 2026-12-10

## Context

Phase 8q (time features) lets a clip's speed change along it: a slow motion in
the middle of a fast clip, a "flash" that starts very fast and settles, the
ready-made curves of editors like CapCut (montage, hero, bullet, flash in, flash
out). Until now a media clip had one exact [`PlaybackSpeed`] (a fraction): the
file's moment at timeline time τ was `source_start + floor(r·τ)`, its length
`floor(S / r)` for a range of `S` ticks, and everything that places a picture
(the blur's regions by source time, the stabilisation's camera path, keyframes
in clip time, the transitions' handles) relied on those two formulas.

A speed curve needs:

1. a mapping from the clip's time to the file's moment that every part of Kadr
   (export, preview, Claude's pictures, the blur and stabilisation analyses,
   Android) computes **identically**, to the tick, on long clips too;
2. its inverse (which moment of the clip starts showing a moment of the file),
   for blur ranges, silences, transitions and subtitles;
3. a length for the clip, and a rule for what happens to the clips after it when
   that length changes;
4. sound that follows the curve without changing pitch, on Windows and Android.

## Options considered

### The mapping

1. **Sample the curve** (a table of file moments every frame) and interpolate.
   Simple, but every consumer must use the same table, the error grows with the
   gaps, and splitting a clip in the middle of a sample changes what it shows.
2. **Integrate numerically in `f64`.** Close, but not exact: two computations of
   the same moment (the export and the blur analysis) can round to different
   frames, and long clips drift.
3. **Exact integral.** Speeds between keyframes follow the keyframe curves of
   decision record 0054 whose integral is a polynomial (linear, ease in, ease out,
   ease in and out, hold), with speeds in whole thousandths and times in ticks.
   The played distance is then a polynomial with rational coefficients, summed
   with integers of any size and rounded down once. Bézier curves have no closed
   integral and are left out.

### Where keyframes live

1. **In clip time** (from the clip's start). Splitting a clip in the middle of an
   eased stretch cannot be described by new keyframes on either part, and
   trimming the start would have to move every keyframe.
2. **In curve time**, with the clip showing a window of its curve
   (`SpeedRamp { curve, curve_time_at_clip_start, timeline_duration }`). Both
   parts of a split share the curve (an `Arc`), each with its own window, and
   show exactly what the clip showed; a trim only moves the window.

### Later clips

1. **Ripple**: later clips on the track move with the clip's end. Surprising
   when other tracks are synchronised to them, and not what a constant speed
   change does today.
2. **Keep them in place**: the clip's start stays, its end follows its new
   length; a longer clip that would overlap the next one is refused by the
   project rules, as a slower constant speed already is. Claude's tools can ask
   to move the later clips of the track by the same amount
   (`shift_later_clips`).

### Sound

1. **FFmpeg's `atempo`** along a curve: a filter graph with a time-varying tempo
   does not exist as such (`atempo` takes one value), and Android has no FFmpeg.
2. **The Rust WSOLA** Kadr already uses on Android (`kadr-media`'s
   `time_stretch.rs`), generalised to follow any mapping from output samples to
   input samples, on both platforms.

## Decision

- A media clip has either one exact speed or a **speed ramp**
  (`MediaSegment::speed_ramp`, `kadr-core/src/speed_ramp.rs`): up to 64
  keyframes in **curve time**, speeds in whole thousandths from 0.1× to 16×,
  curves linear, ease in, ease out, ease in and out or hold. Before the first
  keyframe the first speed applies, after the last one the last speed, so
  trimming a ramped clip longer continues it.
- The file's moment is the **exact integral** of the speed from the curve's
  start, computed with `num-bigint` and rounded down to a tick once
  (`SpeedRamp::source_offset_continued_at`); the inverse
  (`time_in_clip_reaching`) is a binary search over that exact function. A
  clip's length is the last moment whose integral stays within its range.
  Constant-speed clips keep their two formulas unchanged, bit for bit.
- Interfaces give curves as **shapes**: points placed by their share of the clip
  (`SpeedShapePoint`, positions 0 to 1). `speed_curve_fitting` places them at
  their share of the length the clip will have at those speeds. The five
  presets (`SpeedRampPreset`) are shapes.
- `SetClipSpeedRamp` sets or removes a curve in one undo step; `SetClipSpeed`
  replaces a curve with one speed. The clip's **start stays and its end
  follows**; a clip that would grow over the next one is refused. Claude's
  `set_speed_curve` and `set_clip_speed` take `shift_later_clips` to move the
  later clips of the track by the change, in the same undo step. The desktop
  app keeps later clips in place, as for a constant speed.
- Sound is decoded at normal speed over the clip's range, reversed if the clip
  plays backwards (decision record 0116), then stretched by
  `kadr_media::sound_processing::time_stretch::stretch_stereo_along`, whose input position for
  each output sample is the curve's integral: pitch kept, on Windows and Android
  alike. Clips at one speed played forwards keep the backend's own path
  (`atempo` on the computer).
- Everything that places a picture goes through the mapping: the frame
  composer, `clip_geometry`, the blur's source ranges, the stabilisation's
  `frame_time_for`, keyframes (clip time, unchanged), transitions' handles
  (`clip_layers.rs` stays the only place deciding what a track shows), silences
  and subtitles (`timeline_range_showing_source`).
- Format 11 stores `speed_ramp` (and `direction`, decision record 0116) on every
  media clip; files of format 10 and older get `null`.

## Consequences

- Every consumer agrees to the tick: the export, the preview, the blur analysis
  and Android show the same frame at the same moment, and a split clip shows
  what the whole did.
- Bézier speed curves are not possible; the five interpolations cover the
  presets and hand-made curves.
- The integral costs more than a multiplication (big integers, a binary search
  for the inverse): code that maps every sample or pixel row must map once per
  frame or per block, not per sample.
- Sound along a curve depends on the WSOLA's quality on both platforms; sounds
  move by up to ~11 ms once each piece is centred on the integral (the 20 ms
  tolerance of the tests).
- The timeline's thumbnails and waveforms interpolate between a few moments the
  back end computes (`ClipView.sourceTimeMap`) instead of integrating in
  TypeScript.

[`PlaybackSpeed`]: ../../crates/kadr-core/src/clip.rs
