# kadr-render

Draws the pictures visible at one moment into the finished frame (YUV 4:2:0, BT.709),
with their position, scale, rotation, crop and opacity. The same code drives the
preview and the export.

- `GpuRenderer` (`wgpu`: Vulkan, DirectX 12, Metal, OpenGL ES) and `CpuRenderer` (the
  reference), both behind `FrameRenderer`; `create_renderer` picks the GPU when one
  works.
- A single video already at canvas size passes through untouched.
- `TextRasterizer` draws text clips with `cosmic-text`, still or in a `TextPose` of
  their animation (letter by letter, word by word…). `draw_text_tile` draws the small
  moving pictures of an interface's lists.
- `bundled_fonts` lists the 34 font families that are part of Kadr, Inter first
  (`assets/fonts/`; each licence in `assets/fonts/licences/`, authors in
  [THIRD_PARTY_LICENSES.md](../../THIRD_PARTY_LICENSES.md)). To add one: its files,
  its licence, a line in `src/font_library.rs` and a row in the notices.
- Effects: colour adjustment (in both renderers) and `hide_regions` for tracked blurs
  (gaussian, pixelate, solid fill; rectangle or ellipse with soft edges).
- `SourceCorrection` (in `LayerPlacement`) shifts, turns and enlarges the source picture
  inside its layer's window, for video stabilisation, the same way in both renderers.
- Transitions and text animations: `transition_motion` and `text_animation_frame` move
  layers; `text_motion.rs` says how each letter, word or line moves, and
  `text_drawing.rs` draws them there.
- Benchmarks: `cargo bench -p kadr-render`.

- **Depends on:** `kadr-core`, `kadr-media` (without FFmpeg), `wgpu`, `cosmic-text`, `image`, `rayon`.
- **Used by:** `kadr-engine`.
- **Status:** phase 3 complete: GPU compositing (3a), text (3b), effects (3c).

See [docs/rendering.md](../../docs/rendering.md).
