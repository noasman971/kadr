# 0149. The preview seen closer, to place a box to blur

- Status: Accepted
- Date: 2026-12-24

## Context

A box to blur is drawn with a finger on the preview (decision 0140), which is a few
centimetres wide on a phone: a face in the background of a wide video is smaller than
the fingertip that has to go round it. The owner asked to zoom, "to place the blur on
the face better".

On the preview, two fingers already pinch the selected title or clip (decision 0147),
which changes the project. While a box to blur is drawn, nothing is selected there, and
two fingers did nothing.

## Options considered

1. **A magnifying glass above the finger.** It shows where one corner goes, never the
   whole face and its box together, and a second picture has to be drawn.
2. **The back end renders the part shown.** The sharpest, but a frame has to be asked
   for each movement of the fingers: the picture would lag behind them.
3. **The web view enlarges the picture it has**, with a CSS transform, and the box's
   layer shows the same part of the canvas. It follows the fingers at once. The picture
   is softer until a more detailed one comes.

## Decision

- **Option 3**, while a box to blur is drawn (`preview/previewZoom.ts`,
  `BlurOverlay.svelte`): two fingers zoom up to 8 times and move the picture, and what is
  between them stays between them. The picture never leaves the preview. A pinch back to
  the whole picture, *Follow*, *Cancel* and the back button show all of it again.
- **One finger still draws, moves and resizes the box.** On a zoomed picture, a drag
  that starts beside the box moves the picture instead of drawing another box, which
  would lose the first one. A tap still puts a box around it, smaller by as much as the
  picture is larger.
- **A second finger takes back what the first one began**: the box returns to where it
  was. The two never lift together, so nothing is drawn until both are off.
- **A button in the corner** shows the zoom ("1×") and goes closer on the box: 2×, 4×,
  then the whole picture, for a hand that holds the phone.
- **The frame is asked again once the fingers are off**, with up to twice as many pixels
  a side.
- **The project does not change**: no undo step, nothing in the file, nothing exported.

## Consequences

- The box's layer has the part of the canvas shown as its `viewBox`: a finger's place
  is read through the SVG's own matrix, so the boxes, in source pixels, need nothing new.
- A video with a proxy shows no more than its proxy's detail (1280 × 720): enough to
  place a box, not to read a small text.
- Only the blur tool zooms. The crop, the colour picked for a chroma key and the
  placing of titles could use the same functions, but two fingers already mean
  something else there for the last one.
- Checked on the API 36 emulator on 2026-12-24, with real touches: a face 70 pixels wide
  in a 1080p video, zoomed 4.4 times with two fingers, takes a box within a pixel of where
  the finger drew it; *Follow* from a zoomed picture shows the whole of it and blurs the
  face on the whole clip.
