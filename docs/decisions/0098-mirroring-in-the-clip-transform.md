# 0098. Mirroring: two flags in the clip's transform, applied to the cropped picture

- Status: Accepted
- Date: 2026-12-10

## Context

Mirroring a picture (left to right, or top to bottom) is a basic edit: a selfie
video reads backwards, a shot cut into a sequence faces the wrong way. It must draw
the same on the GPU and the CPU, and the crop and tracked blur regions must stay on
the same part of the picture.

## Options considered

1. **An effect** in the clip's effect list. Effects run on pixels after
   positioning; a mirror there would mirror the whole canvas-sized layer, and its
   place in the effect order would matter.
2. **A negative scale.** The scale is animatable and shared with the inspector's
   percentage; a sign in it would show as "−100 %", flip through zero when
   animated, and need every scale user to take absolute values.
3. **Two booleans in the transform**, `is_flipped_horizontally` and
   `is_flipped_vertically`, applied to the source window.

## Decision

- Option 3, file format 8 (a migration adds `false` to every clip).
- The renderer (`kadr-render`, `PictureFlip` in `LayerPlacement`) mirrors the
  **cropped and corrected source window around its own centre**, before fitting,
  scaling and rotation. The **crop stays on the source**: a crop of the left side
  removes the source's left side, which a mirrored clip shows on the right.
  **Tracked blur regions stay in source pixels**, so they hide the same face once
  mirrored; the blur overlay in the app draws them through the same mapping and
  inverts it for new boxes.
- GPU and CPU share the placement maths; `maps_pixels_one_to_one` is false for a
  mirrored layer, so no pass-through shortcut skips the mirror.
- Mirroring is not animated (on or off for the whole clip). The inspector's
  picture section has two toggle buttons, and *Reset* turns them off; the clip's
  menu has both too. Claude: `set_transform` takes `flip_horizontally` and
  `flip_vertically`.

## Consequences

- Rotation and mirroring compose in a fixed order (mirror, then rotate), as in other
  editors.
- A freeze frame, a duplicate and a split keep the flips.
- Replacing a clip's media with a sound turns them off (a sound has no picture).
