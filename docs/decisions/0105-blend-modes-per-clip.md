# 0105. Blend modes: a clip setting, W3C formulas, the GPU reads a copy of the canvas

- Status: Accepted
- Date: 2026-12-10

## Context

Phase 8o gives clips the blend modes of other editors: multiply, screen, overlay, add,
darken, lighten, soft light and difference, besides the usual "normal". They must work
with a clip's opacity (and its keyframes), its transparency (a logo), transitions, and
look the same on the GPU and on the CPU reference renderer.

Questions to answer:

1. where the mode lives in the project;
2. which formulas, on which colour values;
3. how the GPU, which blends with fixed-function hardware, reads the canvas below for
   modes that hardware blending cannot express (overlay, soft light, difference).

## Options considered

For the place:

1. **An effect** in the clip's effect list. Effects change the clip's own pixels; a blend
   mode changes how they meet the canvas, and a clip has exactly one.
2. **A field of the clip**, like its opacity. Simple, always present, one per clip.

For the GPU:

1. **Hardware blend states only.** Multiply, screen, add, darken and lighten can be
   expressed; overlay, soft light and difference cannot.
2. **Render each layer to its own texture, then combine.** General, but every layer
   would pay for it, normal ones included.
3. **Copy the canvas when a blended layer comes**: end the render pass, copy the canvas
   into a "backdrop" texture, start a new pass that keeps the canvas, and draw the layer
   with a shader that reads the backdrop at its own pixel and writes the blended result
   without hardware blending. Normal layers keep the fast path; a frame with no blended
   layer does exactly what it did before.

## Decision

- `Clip::blend_mode` (`kadr-core/src/compositing.rs`), `BlendMode::Normal` by default,
  saved in the `.kadr` file (format 10). Command `SetClipBlendMode`; videos, images and
  titles take one, sound clips and subtitle cues are refused (`validation.rs`). Subtitles
  and background fills (decision 0106) are always drawn normally.
- The formulas are the W3C's "Compositing and Blending Level 1", channel by channel, on
  gamma-encoded R'G'B' from 0 to 1, as image editors apply them. The layer's coverage
  (its alpha × its opacity, transitions and keyframes included) mixes the blended colour
  with the backdrop: `result = backdrop × (1 − coverage) + blend(backdrop, layer) ×
  coverage`. With `Normal`, that is the usual "over". The canvas is always opaque, so the
  backdrop's own alpha never comes into it.
- The CPU applies them in `kadr-render/src/blend_modes.rs`; the GPU in `layers.wgsl`
  (`blended`), with option 3: `record_frame` splits the frame into passes at each layer
  whose mode is not normal, copies the canvas to `OutputTargets::backdrop` before it, and
  draws it with the `*_blended_layer` pipelines (no hardware blending, binding 6 = the
  backdrop, read with `textureLoad` at the fragment's pixel).

## Consequences

- Each blended layer costs one canvas copy and one more render pass; normal layers cost
  nothing more. A frame with many blended layers is slower on the GPU, still far below
  decoding and encoding.
- Blending happens in gamma-encoded values like other editors, not in linear light: an
  "add" of two mid-greys is lighter than physics would say, as users expect.
- Shortcuts that copy pictures as they are (`VisualLayer::changes_colors`,
  `maps_pixels_one_to_one`) must keep asking about the blend mode: a lone canvas-sized
  video in "multiply" over the background is not the video.
- `gpu_matches_cpu.rs` checks every mode with a blended layer between normal ones
  (`every_blend_mode_matches`), the export tests check them through the whole pipeline.
