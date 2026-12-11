# 0108. One fixed order for a clip's picture effects, colour settings included

- Status: Accepted
- Date: 2026-12-10

## Context

Phase 8o adds tint, hue, highlights and shadows to the colour adjustment, and three
picture effects: sharpening, a vignette and a chroma key. With the existing tracked
blurs, stabilisation, colour adjustments, colour LUT, opacity, transitions and the new
blend modes, a clip's picture goes through many steps, and the result depends on their
order: a vignette before the LUT is coloured by it, a key after a grade removes another
colour than the one picked, a sharpening after the key sharpens its edge.

The order must be the same on the GPU and the CPU, documented, and not depend on the
order effects were added in (except where it already did: colour adjustments apply in
list order).

## Options considered

1. **The effect list's order for everything.** Flexible, but every new combination is a
   new case for the renderers' tests, a user can make a key read a graded picture by
   accident, and Claude must reason about the list.
2. **One fixed order**, chosen like other editors: what repairs the source first, then
   what removes the screen, then the look, then what frames the result.

## Decision

A clip's picture goes, for each canvas pixel it covers, through:

1. **tracked blurs**, on the source picture (decision 0008), and the
   **stabilisation** correction (decision 0053): which source pixel is shown;
2. sampling, and **sharpening** (an unsharp mask on brightness at ± one source pixel,
   strength 2 × amount): it sharpens the picture as filmed, before the grade amplifies
   noise;
3. the **chroma key** (decision 0107): transparency and spill, on the sharpened colours
   as filmed;
4. the **colour adjustments**, in list order, each doing in turn: exposure, contrast,
   highlights and shadows, saturation, hue, temperature, tint, then a clamp to 0–1
   (`kadr-render/src/color_adjustment.rs`);
5. the **colour LUT** (decision 0052);
6. the **vignette**, relative to the clip's window (what its crop keeps): `1 − amount ×
   smoothstep(1 − softness, √2, d)`, `d` the distance from the window's centre with
   the edges' middles at 1;
7. the clip's **opacity** (keyframes and transition motion) × the picture's alpha;
8. the **blend mode** with the canvas below (decision 0105).

Highlights and shadows add `shift × 0.25 × w(Y)` to every channel, with
`w = 6.75 Y (1 − Y)²` for shadows and `6.75 Y² (1 − Y)` for highlights (peaks of 1 at
Y = 1/3 and 2/3, zero at black and white). Hue turns (Cb, Cr) around grey keeping Y;
tint removes `0.1 × tint` from green and adds half of it to red and to blue.

Sharpening and the vignette are effects of their own (`EffectKind::Sharpen`,
`EffectKind::Vignette`), one of each per clip, not fields of the colour adjustment: a
clip can have several colour adjustments, and a vignette applied twice would not mean
anything. The app's colour section shows them with the colour settings, and its Reset
removes them with the adjustment and the LUT; Claude has `set_sharpening` and
`set_vignette`.

## Consequences

- The background fill (decision 0106) takes steps 1, 4 and 5 only.
- Every shortcut that copies pictures as they are asks `VisualLayer::changes_colors`,
  which knows about every step here; a new step must be added there too.
- The GPU uniforms carry 3 rows per colour adjustment and one row each for the key,
  spill, sharpening and vignette (`gpu/mod.rs`, `layer_uniforms`); `layers.wgsl` and the
  CPU follow the same numbered order.
