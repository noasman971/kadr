# 0090. Title styling: one style model, effects drawn on the text's picture by the CPU

- Status: Accepted
- Date: 2026-12-10

## Context

Phase 8l gives titles the styling of modern editors: an outline, a shadow, a glow, a box
behind the lines, bold, italic and underline, a letter case shown without changing the
words, and letter and line spacing. Subtitle tracks (decision 0056) already had bold, an
outline or a box; users expect the same shadow, glow, italics, case and spacing there.

Questions to answer:

1. where the style lives, and how requests change part of it;
2. who draws the effects, so the GPU and CPU renderers agree;
3. what bold and italic do when a font has no such face;
4. how the project file changes.

## Options considered

1. **Effects in the GPU shaders** (an outline from a signed distance field, blurs on the
   GPU). Fast, but every effect would be written twice (WGSL and the CPU reference), and
   the two would have to agree to the GPU-vs-CPU tests' thresholds.
2. **Effects drawn once, on the CPU, into the text's picture.** Texts are already
   rasterised on the CPU (`TextRasterizer`, cosmic-text) and drawn as a picture layer by
   both renderers; the effects become part of that picture, so both renderers show the
   same pixels by construction.
3. **Several layers per title** (one per effect). More flexible, but transforms,
   opacity, animations and transitions would have to treat a title as several layers.

For missing faces:

1. Refuse bold on a font without a bold face: surprising, every editor allows it.
2. **Use the font's face when it has one, make it otherwise**, and say which.

## Decision

- `TextStyle` (in `kadr-core`) holds the whole look: `is_bold`, `is_italic`,
  `is_underlined`, `letter_case`, `letter_spacing_in_pixels`, `line_spacing`, and four
  optional effects, `outline`, `shadow`, `glow`, `background` (`text_style.rs`). An
  effect that is `None` is off. Lengths are canvas pixels, like the font size.
- `SubtitleStyle` shares `is_italic`, `letter_case`, `letter_spacing_in_pixels`,
  `shadow` and `glow` (the same types). Its outline and box stay the subtitle backdrop:
  a box per line suits subtitles, one box around the block suits titles.
- Requests change part of a style through `TextStyleChanges` (each field optional, an
  effect either removed or changed, turned on with defaults suited to the size): the
  desktop app and Claude's tools read their requests into it, so both change a style
  the same way. Validation stays in `validation.rs` (`find_title_style_problem`).
- Effects are drawn by `kadr-render` on the CPU, on a coverage plane of the letters
  (`text_effects.rs`): the outline from an exact Euclidean distance transform, the
  shadow and glow from three box blurs (close to a Gaussian, in time independent of the
  radius), the glow brightened as `1 − (1 − blurred)^(6 × strength)` so it is soft and
  never a hard halo, the box from a rounded rectangle's signed distance. Bottom to top:
  box, shadow, glow, outline, letters. The picture's margins are the same on both sides
  so a title's position does not move when an effect is added.
- Bold uses the font's own bold when the family has a face of weight 600 or more, or a
  variable weight axis reaching it (Inter Variable, the bundled font); otherwise the
  letters are thickened by a thirty-sixth of their size on each side, with extra
  letter spacing so they do not touch. Italic uses the font's italic face, otherwise
  cosmic-text slants the letters. `kadr_engine::fonts::font_face_support` tells which,
  for the app's inspector and Claude's `get_clip`.
- Letter case is applied when drawing; the words stay as typed (`LetterCase::applied_to`).
- The `.kadr` format goes to version 7, with a migration giving older titles and
  subtitle tracks the plain values.

## Consequences

- Both renderers show identical styled titles; the GPU-vs-CPU test covers a title with
  every effect at once.
- A title's picture is larger than its letters by the effects' reach; code placing a
  title on the canvas uses the picture's centre, which stays the letters' centre.
- Effects cost CPU time when a title's picture is made (a few milliseconds for a large
  title with a glow); pictures are cached per title and only redrawn when the title, its
  style or its typed-on reveal changes.
- A new effect needs a field in both style structs if subtitles share it, a migration,
  a check in `validation.rs`, and a layer in `text_effects.rs`.
