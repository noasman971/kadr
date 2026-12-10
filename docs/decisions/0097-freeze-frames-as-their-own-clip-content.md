# 0097. Freeze frames: a clip content of their own, inserted at a cut, pushing the track

- Status: Accepted
- Date: 2026-12-10

## Context

A freeze frame holds one picture of a video for a while, as CapCut's "Freeze": the
video stops on that picture, then plays on. It must render the same in the preview,
the export (GPU and CPU) and on Android, keep the clip's look at that moment (crop,
flips, colour, blur), and leave the time mapping alone (phase 8q will add reverse
and speed curves to it).

## Options considered

For the model:

1. **A speed of zero** on a piece of the video. Speed is a ratio used to map times
   everywhere (sound, keyframes, analyses); zero divides by zero, and 8q will
   rework that mapping.
2. **Export the picture to an image file** and add an image clip. A file on disk the
   user did not ask for, lost colour precision, and nothing tells it came from the
   video.
3. **A new clip content, `FrozenFrame { media_asset_id, source_time, duration }`**:
   one moment of a video, held for a duration. Every place that decodes a clip's
   picture reads that moment, whatever the timeline time.

For the timeline:

1. **Overlay the still above the clip** on another track: nothing moves, but the
   video goes on underneath and the sound plays on.
2. **Cut the clip and insert the still**, the rest of the clip and the later clips
   of the track moving later.

## Decision

- Model: option 3, `ClipContent::FrozenFrame` (file format 8). Its source time
  never changes with the timeline time (`source_time_continued_at` returns it), so
  the frame composer, transition handles and the clip geometry show that picture
  everywhere its track draws it. It has no sound, no speed (refused), and can be
  trimmed to any length, like a picture.
- Timeline: option 2. `FreezeFrame` cuts the video at the moment, inserts the
  still (`Clip::frozen_at`), then the rest of the clip; **the rest and every later
  clip of the track move later** by the duration. Other tracks stay, except
  **subtitle tracks, which get the same time inserted** so the words stay on the
  voice (the reverse of `RemoveClipParts`, decision 0051). One undo step.
- At the clip's **start**, nothing is cut: the still goes before the clip and takes
  its entry transition. At its **end**, the still holds the **last picture** (one
  tick before the end) after the clip and takes its exit transition.
- The still keeps the clip's look at that moment: crop, flips, colour, LUT, its
  animated values as they are then, and its effects. A copied **tracked blur keeps
  only the samples around the held moment** (`TrackedBlur::reduced_to_moment`),
  which hide the same area there.
- **Blur and stabilisation analyses are refused on a freeze frame**: two pieces of
  one cut freeze would have the same footage, so a landing analysis could not tell
  which piece it measured. A freeze frame of a blurred clip is already blurred.
- Tools snap the moment to the clip's edges within half a frame, as for other edits.
- App: the clip's menu, *Freeze frame…* at the playhead, with the length (3 s by
  default); the freeze frame is selected and its inspector says which moment it
  holds. Claude: `freeze_frame`.

## Consequences

- Rendering needs no new code path: the composer asks the content for its source
  picture, and freeze frames share the video decoder (and its proxies in the
  preview). The engine test `clip_operations_export.rs` checks the held frame in the
  export, CPU and GPU, and in the preview.
- Code matching on `ClipContent` has a fourth case; code reading a clip's file uses
  `Clip::media_asset_id`, which covers both.
- Removing a freeze frame with *Delete and close the gap* gives the original timing
  back, apart from the cut it left in the clip.
