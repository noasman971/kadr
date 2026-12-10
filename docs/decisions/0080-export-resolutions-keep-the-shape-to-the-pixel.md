# 0080. Export resolutions keep the project's shape to the pixel

- Status: Accepted
- Date: 2026-12-10

## Context

Phase 8j adds export resolutions next to the project's own size: 480p, 720p,
1080p, 1440p (2K) and 4K, in the project's shape, in the app and for Claude. A
resolution names the shorter side; the longer side follows the project's shape.

H.264 in 4:2:0 needs even sides, and the shape rarely divides evenly: 16:9 at
480 pixels is 853.3 × 480, 4:3 at 480 is 640 × 480 but 4:5 at 720 is 720 × 900
only by luck. Until now an export of another size than the project's had to have
**exactly** its proportions (`width × reference height == height × reference
width`), or it was refused as "another shape" (the picture would be distorted or
badly framed, and Claude would export something it never looked at). With that
rule, 480p of a 16:9 project could not exist.

## Options considered

1. **Exact proportions only.** Offer a resolution only when its size is exact
   (720p, 1080p, 1440p and 4K of 16:9; none at 480p). Simple, but 480p, the most
   requested small size, disappears for the most common shape, and most sizes of
   other shapes (4:5, 21:9, a custom canvas) disappear at every resolution.
2. **Odd sides.** Encode 853 × 480. Players and phones handle odd sizes badly
   (cropped or padded), and our encoders refuse them.
3. **Even sides, and the shape kept to the pixel.** Round the longer side to the
   nearest even number, and accept as "the same shape" any size whose picture,
   drawn at that size, would miss or overflow by at most one pixel on one side:
   `|width × reference height − height × reference width| ≤ reference height` (one
   pixel of width) or `≤ reference width` (one pixel of height).
4. **Letterbox the rest.** Export the exact proportion inside an even frame with a
   bar of one pixel. A coloured line at the edge is worse than the stretch it avoids.

## Decision

Option 3. `ExportResolution::picture_size_for` (in `kadr_engine::export_presets`)
computes the size with integer arithmetic: the shorter side is the resolution, the
longer one `side × longer / shorter` rounded to the nearest even number; it answers
`None` when the longer side would pass 8192 pixels (the encoders' limit, the
canvas's maximum). `has_shape_of` is the to-the-pixel rule, and
`project_at_export_size` uses it instead of exact proportions: a size within the
rule scales the project; anything else is still refused as another shape.

The front end mirrors both (`apps/desktop/src/lib/export/exportSizes.ts`) to list
the sizes and to decide whether a preset changes the project's shape first.

## Consequences

- Every resolution exists for every shape up to 8192 pixels: 854 × 480 for 16:9,
  480 × 854 for 9:16, 640 × 480 for 4:3, 1440 × 1800 for 4:5, 5120 × 2160 for
  2560 × 1080.
- The export scales the canvas by slightly different factors horizontally and
  vertically (854 / 1920 and 480 / 1080 differ by 0.04 %). Positions and text sizes
  are scaled by the canvas scale as before; the difference is under a pixel and
  rendering samples pixel centres without anti-aliasing at the border, so no seam
  or bar shows.
- 856 × 480 or 854 × 482 for a 16:9 project are still "another shape": the rule is
  one pixel, not a percentage, so it never lets a visible stretch through.
- The fixed presets (YouTube 1080p, 4K, TikTok · Reels · Shorts, Square) keep
  their sizes; in the app they are listed only when their shape is not the
  project's (otherwise they repeat a resolution).
