# 0107. Chroma key: distance in BT.709 chroma, spill removed along the key's direction

- Status: Accepted
- Date: 2026-12-10

## Context

Phase 8o adds a chroma key: a green or blue screen behind a person becomes transparent,
so the tracks below show through. Kadr's rule holds: classic image processing, no AI,
no model file. The key colour is picked on the preview in the app, or read on the clip
by Claude; similarity and softness set which colours go; spill suppression removes the
screen's colour reflected on the subject's edges. Both renderers must agree, and the
key must not depend on how bright the screen is (screens are never evenly lit).

## Options considered

1. **Distance in RGB** to the key colour. Simple, but a shadow on the screen is far from
   its lit part in RGB: the folds and the subject's shadow stay.
2. **Hue range in HSV.** Ignores brightness, but hue is unstable near grey (a grey
   shirt's hue jumps around) and needs a second threshold on saturation.
3. **Distance in BT.709 chroma (Cb, Cr)**, the colour without its brightness, as video
   keyers (and the decoder's own colour space) do. A darker part of the screen keeps
   roughly its chroma direction; greys sit at the centre, far from a saturated screen.
4. **Despill by clamping green** to the mean of red and blue. Only works for green, and
   shifts the subject's colours even where no spill is.

## Decision

- An effect `EffectKind::ChromaKey(ChromaKey)` (`kadr-core/src/effect.rs`), one per clip,
  videos and images only (`validation.rs`), settings from 0 to 1: `key_color`,
  `similarity` (default 0.2), `softness` (0.1), `spill_suppression` (0.5). `.kadr`
  format 10. The defaults keep greys opaque (about 0.36 from a green screen's chroma).
- For each pixel (`kadr-render/src/picture_effects.rs`, `keyed` in `layers.wgsl`), with
  `Cb = (B − Y) / 1.8556`, `Cr = (R − Y) / 1.5748` on gamma-encoded R'G'B':
  - `distance` = the Euclidean distance between the pixel's and the key's (Cb, Cr);
  - opacity = `clamp((distance − similarity) / softness, 0, 1)` (a hard edge at
    softness 0), multiplied into the picture's own alpha;
  - spill: within `0.5 × spill_suppression` past the transparent zone, the part of the
    pixel's chroma along the key's chroma direction is removed (all of it at the edge,
    none at the band's far side), keeping its brightness. Other colours are untouched.
- The key reads the colour **after sharpening and before the colour adjustments**
  (decision 0108): grading a clip never changes what its key removes.
- Picking: `kadr_engine::still_frames::clip_color_around` averages the 5 × 5 pixels of
  the clip's source picture (tracked blurs applied, before crop, steadying and key)
  around a point in source pixels. The app's eyedropper (`KeyColorPickerOverlay`) turns
  a click into that point with the clip's mapping, as the blur overlay does; Claude's
  `set_chroma_key` takes `pick_color_at` with the point and a time.
- A keyed clip is never treated as opaque: its background fill (decision 0106) is
  drawn whole under it.

## Consequences

- A screen lit unevenly keys well as long as its colour stays in one chroma direction;
  very dark parts of a screen (near black, with almost no chroma) may stay: the
  similarity is the knob, and the tool's help says so.
- Spill removal only touches colours near the key and only along its hue, so a red
  shirt keeps its colour with a green key.
- `gpu_matches_cpu.rs` checks two keys over a soft-edged subject; the MCP tests check
  picking on the clip and the transparent result; the export test checks a keyed green
  screen over a red track.
