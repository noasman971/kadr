# 0116. Playing clips backwards: a direction on the clip, frames read in forward windows, handles flipped

- Status: Accepted
- Date: 2026-12-10

## Context

Phase 8q lets a video or sound clip play backwards, with its sound reversed too
or muted by choice. Three things are hard:

1. **Decoding.** Decoders read forwards: each frame needs the ones before it,
   back to a keyframe. Asking for frames in decreasing order makes a decoder
   seek and decode a whole group of pictures for every frame shown (up to 60
   decodes per frame with a keyframe every two seconds at 30 fps). This must
   work in the export, in the preview (where proxies help), and on Android
   (MediaCodec), with bounded memory.
2. **Everything placed by source time.** Tracked blur regions and the
   stabilisation's camera path belong to the file's frames; keyframes, crop and
   transforms belong to the clip's time; transitions need handles (source beyond
   the clip's edges).
3. **Undo and the file format.** Reversing must be one undo step, and survive
   splits, trims and speed curves.

## Options considered

### Representation

1. **A negative speed.** Every formula and rule that assumes a positive speed
   (lengths, sound tempo, validation) would need a sign case, and "backwards
   without sound" has no place.
2. **A direction on the media clip**: `PlaybackDirection { Forward, Reversed,
   ReversedWithoutSound }`, independent of the speed or speed curve. The clip's
   time runs forwards as always; only the mapping to the file is mirrored.

### Decoding

1. **Transcode a reversed copy** of the range first. Slow before the first
   frame, uses disk, and must be redone after every trim.
2. **Decode the whole range into memory.** Unbounded memory for long clips.
3. **Forward windows with a bounded cache.** Read a window of frames forwards
   (one seek), keep them, hand them out in any order; forget frames far from
   the one asked for once over a memory budget.

## Decision

- Media clips carry a **direction** (`MediaSegment::direction`, format 10).
  `SetClipDirection` changes it in one undo step; still images are refused.
- The mapping is mirrored: the clip's start shows the end of its range. With
  `played(τ)` the source played since the clip's start (one speed or a speed
  curve, decision record 0115), a reversed clip shows
  `source_end − 1 tick − played(τ)`. Splitting and trimming keep every moment
  (trimming the start of a reversed clip moves the end of its range).
- **Handles flip**: before the clip's start (under an entry transition) the
  source continues *later* in the file; after its end, *earlier*. Where the file
  runs out, the first frame is held in the after-handle and the last frame in
  the before-handle (decision record 0058's rule, mirrored).
  `clip_geometry::handle_holding_first_frame` and `last_frame_held` say which.
- **Reverse decoding** is `kadr-engine`'s `ReversedFrameSource`, a wrapper
  around any `VideoFrameSource` (the original file or a proxy, FFmpeg or
  MediaCodec). It reads windows forwards, numbered at the file's nominal frame
  rate and read at nominal frame starts (as the analyses read them), keeps them
  in a `BTreeMap` within a **384 MB** budget, a window being half the budget
  (2 to 120 frames: about 60 of 1080p, 15 of 4K), and forgets the frames
  farthest from the one asked for past the budget. When requests go up again,
  windows are read forwards from the frame asked for. The frame composer wraps
  a source in it whenever a clip is reversed, so the export, the preview and
  Android all use it.
- **Blur and stabilisation** stay by source time: the blur's region at a
  moment is looked up at the source moment the reversed mapping gives, the
  range to analyse is the source range shown (`source_range_shown`), and a
  stabilised reversed clip shows each frame with the correction measured for
  that frame. **Keyframes, crop and transforms** stay in clip time: an
  animation still runs forwards.
- **Sound**: `Reversed` reverses the decoded samples (decoded at the clip's
  speed for one speed, at normal speed then stretched for a curve);
  `ReversedWithoutSound` asks for no sound at all. Automatic subtitles and
  silence removal work on the sound as it is heard: a clip reversed without
  sound is silent there, and a change of direction counts as a change of the
  timeline for a transcription under way.

## Consequences

- One decode per frame shown plus one group of pictures per window, in every
  playback direction, with memory bounded whatever the clip's length.
- Scrubbing backwards and forwards across a window edge can read a window
  again; the preview's proxies make that cheap.
- A reversed clip's first frames need a window to be read before the first
  frame appears (one seek and up to 120 decodes): the preview may wait a moment
  on a jump into a reversed 4K clip.
- New code that maps clip time to source time must go through the clip's
  mapping (`MediaSegment::source_time_continued_at`,
  `timeline_range_showing_source`), never `source_start + speed × t`.
