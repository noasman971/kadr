# 0150. Titles on the phone, moved and pinched on the preview

- Status: Accepted
- Date: 2026-12-21

## Context

Slice 9l of the mobile catch-up (decision 0140) brings titles to the phone.
On the computer a title is added with *Text*, its words and look change in
the inspector, its position, size and turn in the inspector's transform
fields or with the mouse on the preview, and its entry and exit animations
in the inspector's Animation part. The phone has no inspector, a finger
hides what it touches, and the preview is a few centimetres wide.

Three things were missing for the phone:

- The front end did not know where a title's picture is on the canvas. The
  desktop draws its transform box from the clip's position and scale only;
  a title's picture size depends on its words, font, effects and margin,
  which only the text rasteriser knows.
- Moving a picture changes `positionX` and `positionY` together. With one
  `setClipValue` request per value, one move made two undo steps, and an
  undo in between would leave the title half moved.
- The desktop's animation edits (`textAnimationEdits.ts`) imported the
  desktop's editor state, which the phone cannot import (only plain `.ts`
  files without packages, CLAUDE.md "Mobile editor").

## Options considered

1. Draw the box on the phone from the clip's values and a guessed size —
   simple, but the box would not match the title (a shadow, a caption box,
   two lines), and a finger aimed at the words would miss.
2. Ask the back end where the title's picture is, as the blur tool asks for
   a clip's overlay — one more command, but the box is the rendered
   picture's, through the same placement the renderer uses.
3. Let fingers change the values on the fly, one `setClipValue` request per
   frame of the gesture — the preview would follow the finger, but every move
   would make dozens of undo steps and saves.

## Decision

**Option 2, with the change sent once, when the fingers lift.**

- `kadr_engine::clip_geometry::title_placement` maps a title's rasterised
  picture onto the canvas at a timeline moment (`plan_clip_layer`'s
  placement, the picture's size from `fonts::title_picture_size`, which
  rasterises the words with the engine's font checker and keeps the last
  size measured). `kadr-app-backend`'s `title_overlay_at` answers it as a
  `TitleOverlay` (picture size, picture-to-canvas matrix), and the phone's
  `get_title_overlay` command serves it.
- **One finger on the title moves it; two fingers pinch it larger or smaller
  and turn it** (a turn within 5° of a quarter turn lands on it, since
  pinching fingers also turn a little). The dashed box follows the fingers
  (`pictureGestures.ts`, pure functions), and when they lift the change is
  sent as one new request, `setClipValues`: several values of one clip in
  one undo step (labelled by the value when they share one, "move and resize
  the picture" otherwise), refused whole when one is out of range, a
  keyframe at the playhead for an animated value. A tap on the title opens
  its words; a tap beside it lets it go.
- **Titles have lanes on the touch timeline**, above the subtitle lanes: one
  per video track other than the main one (the *Titles* tracks the back end
  adds). A tap selects a title, a second tap opens its words, its handles
  move its edges and a finger on it moves it along its lane, between the
  clips around it (`titleLanes.ts`). Selecting a title brings the playhead
  onto it, after its entry animation, so its box shows on the preview.
- **The tools** (decision 0140's row): with nothing selected, *Text* after
  *Split* (later slices put *Add* and *Music* between them); with a title,
  *Split*, *Words*, *Style*, *Animation* and *Delete* (the title's place
  stays empty, as for a cue). *Text* asks for the words first, with the kind
  of title (title, subtitle, big word: the back end's `TitleStyle`), and adds
  the title at the playhead's frame.
- **Style** offers the computer's seven built-in looks
  (`built_in_title_style_presets`, applied by the phone's
  `apply_title_style` command in order with the edits), nine colours, the
  size (2 % to 30 % of the canvas height, sent when the finger leaves the
  slider) and bold. Saved looks of the computer's settings file stay there.
- **Animation** uses the desktop's edits: `TextAnimationEdits` now takes the
  editor it sends through (`ClipEditor`: `edit` and `clipOfOpening`), which
  the desktop's inspector and the phone's title tool each give.

## Consequences

- The box is the rendered picture's, effects and margin included; a title
  with an animation at the playhead is boxed as it rests, which is where a
  finger expects it.
- A move or a pinch is one undo step and one save, whatever its length; the
  preview shows the new place once the edit is answered, the box before.
- Rasterising a title to measure it costs a few milliseconds per request; the
  last size is kept, so a still playhead asks once.
- Fonts, alignment, outline, shadow, glow and box settings stay on the
  computer for now; keyframes by hand come with 9r.
