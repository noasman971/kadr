# 0106. Background fill: a layer under the clip, its blurred copy made once on the CPU

- Status: Accepted
- Date: 2026-12-10

## Context

A landscape video in a vertical project leaves bands of background colour above and
below it. Phone editors fill them with a blurred, enlarged copy of the video ("canvas
blur"), or a colour. Phase 8o adds both, per clip, in the app and for Claude, drawn the
same by the GPU and the CPU, and working with the clip's crop, stabilisation, mirror
(phase 8m), colour settings and transitions.

Questions to answer:

1. what the fill covers, and what of the clip it follows;
2. who makes the blur, so the two renderers agree;
3. how the fill behaves while its clip dissolves in or out.

## Options considered

For the blur:

1. **A Gaussian blur on the GPU**, and the same on the CPU. Two implementations of a
   large-radius blur that must agree, and on the CPU a radius of a tenth of the canvas
   is slow at 4K.
2. **Downscale, box-blur a small picture, draw it enlarged**: made once per frame on the
   CPU in `kadr-render`, drawn as an ordinary picture by both renderers. The small
   picture has a few pixels per blur radius, so its cost hardly depends on the canvas
   size, and both renderers show the same pixels except for their usual bilinear
   interpolation.

For dissolves (the clip fading in over the previous clip):

1. **Draw the fill under the whole canvas**, the clip over it. While the clip is half
   transparent, its fill shows through it: the clip looks bluer than a plain dissolve.
2. **Leave a hole in the fill where the clip is opaque** (`VisualLayer::covered_by`): the
   fill is drawn only around the clip's window, so a dissolve mixes the old clip with
   the new clip's window and with its fill around it, exactly as without a fill.

## Decision

- `Clip::background_fill: Option<BackgroundFill>` (`kadr-core/src/compositing.rs`):
  `BlurredCopy { blur_strength }` (0 to 1, default 0.5) or `Color { color }` (opaque).
  Videos and images only (`validation.rs`); command `SetClipBackgroundFill`; `.kadr`
  format 10.
- The fill is a layer of its own, drawn just under its clip (`frame_composer.rs`,
  `background_fill_under`), sized to cover the whole canvas
  (`LayerSizing::FillCanvas`, centred, cropped to the canvas). It hides the tracks below,
  like the clip would if it covered the canvas.
- It keeps the clip's crop, source correction (stabilisation) and every placement field
  it does not set (so the mirror of phase 8m), and follows its transition motion
  (opacity, slide, zoom), but not its own position, scale, rotation or opacity: those
  place the clip over its fill. A blurred copy gets the clip's colour adjustments and
  LUT (the bands match the graded clip), not its chroma key, sharpening or vignette; a
  colour is drawn exactly as chosen (grading it with the clip turned a chosen navy into
  purple in the first visual check). Both are drawn in the normal blend mode.
- The blurred copy (`kadr-render/src/background_fill.rs`): radius = strength × a tenth
  of the canvas's shorter side; cells of a third of the radius become the pixels of a
  small picture, each the premultiplied average of up to 8 × 8 points of the clip's
  picture in its covering placement; three box blurs of three small pixels each; drawn
  enlarged. Below a radius of one pixel, the clip's own picture is drawn enlarged. A
  colour is a one-pixel picture.
- When the clip is opaque (a YUV picture, opacity keyframes at 1, no chroma key, normal
  blend), the fill gets the clip's window as `covered_by` and is not drawn inside it;
  when that window covers the canvas, the fill is not drawn at all (no cost for a
  portrait clip in a vertical project). Transition opacity does not end the hole: the
  clip and its fill fade together.
- The preview draws it like the export (same frame composer); proxies are used for the
  copy as for the clip.

## Consequences

- One more layer per filled clip, and a small CPU blur per frame (a few thousand pixels
  whatever the canvas size).
- A fill under a semi-transparent clip (opacity below 1, a key, another blend mode) is
  drawn whole: there, seeing the fill through the clip is what the settings ask for.
- `gpu_matches_cpu.rs` checks the fills and a dissolving clip with its fill;
  `compositing_export.rs` checks a vertical project and a dissolve through the export.
