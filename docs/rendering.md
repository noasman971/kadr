# Rendering

How Kadr turns the pictures visible at one moment into a finished frame. Code:
`kadr-render` (renderers), `kadr-media` (picture types and colour conversions),
`kadr-engine` (which clips are visible).

## Pictures stay in YUV

Videos store pictures as **YUV 4:2:0**: a full-size brightness plane (Y) and two
quarter-size colour planes (U, V). Converting to RGBA and back used to cost more than
decoding and encoding together (phase 2 measurements), so Kadr now keeps YUV from end
to end:

```mermaid
flowchart LR
    decoder[Decoder] -->|Y, U, V planes copied as they are| renderer
    images[PNG / transparent images] -->|RGBA| renderer
    renderer[Renderer: GPU or CPU] -->|Y, U, V planes, BT.709| encoder[Encoder]
```

- 8-bit YUV 4:2:0 sources are copied plane by plane, with no conversion.
- Other YUV layouts (4:2:2, 10-bit…) are converted to 8-bit 4:2:0 by swscale.
- HDR and BT.2020 videos are converted to SDR BT.709 by the media backend (decision
  record [0072](decisions/0072-hdr-videos-become-sdr-at-the-decoder.md)): the renderers
  only ever get SDR pictures.
- RGB and transparent pictures become RGBA.
- **Pass-through**: a single opaque video already at the canvas size and in BT.709 is
  handed to the encoder untouched — nothing is drawn at all, nor copied. A colour effect
  or a stabilisation's correction turns this off.

## Colours

Every YUV ↔ RGB conversion goes through `kadr_media::YuvColorSpace`:

| | Values |
|---|---|
| Matrix | BT.601 (standard definition, JPEG) or BT.709 (HD). Unknown: BT.709 from 1280 pixels wide or 720 lines up, BT.601 below, like Android and video players |
| Range | Limited (Y 16–235, the norm for video) or full (0–255). Unknown: limited, except the old `yuvj` formats |

The coefficients are computed once from the matrix weights (Kr, Kb) and the range, and
the **same numbers** feed the CPU conversion code and the GPU shaders. Exports are
always **BT.709, limited range**, and the MP4 says so (colour space, primaries, transfer
characteristic and range tags), so players show the colours as intended. Phase 2
exports were BT.601 without tags, which shifted HD colours slightly.

## The two renderers

Both implement `FrameRenderer::render_frame(canvas, layers) → YUV frame`.
`create_renderer(RendererPreference::GpuIfAvailable)` picks the GPU when one works and
falls back to the CPU otherwise; `kadr-cli render --cpu` forces the CPU.

### GPU (`wgpu`)

Runs on Vulkan, DirectX 12, Metal or OpenGL ES, chosen by `wgpu`.

1. Each layer's picture is uploaded as is: three single-channel textures for YUV (the
   colour conversion happens in the fragment shader), one RGBA texture otherwise.
   Textures are reused from frame to frame, and a picture that is the same as on the
   frame before (a title, a still image) is not uploaded again.
2. Each layer is drawn onto an RGBA canvas as a quad. Its four corners come from the
   same `LayerGeometry` as the CPU renderer (fit, scale, rotation, position), the crop
   moved through the inverse of the source correction gives the texture coordinates,
   and straight-alpha blending does the rest. A layer with another blend mode than
   normal (decision record 0105) ends the render pass: the canvas is copied into a
   "backdrop" texture, a new pass keeps the canvas, and the layer is drawn without
   hardware blending by a shader that reads the backdrop at its own pixel.
3. Two passes turn the canvas into the Y plane and, with two render targets at once,
   the U and V planes (each from the average colour of its 2×2 block).
4. The three planes are copied back to the CPU for the encoder, through buffers of the
   frame's own: an export sends the next frame while the GPU draws this one
   (`FrameRenderer::start_frame`, `gpu/read_back.rs`).

The renderers alive at one time (the preview, an export) share one device and its
programs (`gpu/device.rs`), except on OpenGL; a device the system takes away is
replaced and the frame drawn again. The device closes with the last renderer, on its
thread; only the driver stays loaded until the program ends. The graphics card is
searched through Vulkan first, then Metal, then DirectX 12, and through all of them with
OpenGL only when none has one: searching them all took most of a renderer's start.

Shaders: `crates/kadr-render/src/gpu/layers.wgsl` and `yuv_output.wgsl`.

Validation errors from the GPU are captured per frame and returned as
`RenderError::GpuFailure` instead of crashing.

### CPU (reference)

Inverse mapping: for each canvas pixel the layer may cover, find the source point
(undoing position, rotation, scale, crop and the source correction), sample it
bilinearly, blend it. Rows run in parallel. YUV layers are converted to RGBA first
and the result is converted to BT.709 YUV at the end. The CPU renderer is the
**reference**: the GPU must match it.

## Text

Text clips are laid out and rasterised by `cosmic-text` into a transparent RGBA
picture just large enough for the words (plus a margin for overhanging glyphs), then
drawn like any other layer — but at their **native size**: one picture pixel per canvas
pixel (`LayerSizing::NativePixels`), so a 64-pixel font is 64 pixels tall in the video,
before the clip's own scale. Videos and images keep `FitInsideCanvas`.

- **34 font families are bundled** (`crates/kadr-render/assets/fonts/`, listed in
  `font_library.rs`, decision record 0155; licences beside them and in
  `THIRD_PARTY_LICENSES.md`), Inter being the default one. A bundled family is always
  drawn from Kadr's file, so it looks the same on every machine. Inter's variable font
  names itself "Inter Variable"; styles asking for "Inter" are redirected to it.
- **System fonts** serve the other families a user picks and the characters the bundled
  fonts lack (emoji, many scripts). They are looked for once per program, the first time
  a title needs one. A family found nowhere is drawn in Inter.
- Line breaks start new lines; lines are not wrapped. Alignment (left, centre, right)
  lines each line up within the widest one.
- The export rasterises each text clip once and reuses the picture while its words and
  style stay the same.

### Animated titles

Decision record 0155. A title whose letters move is drawn again on every frame, on one
thread:

1. `text_layout.rs` lays the text out **once and whole** and keeps, for each glyph, its
   small picture and its outline.
2. `text_motion.rs` gives each unit (the text, a line, a word, a letter) its motion at
   that moment: a pure function, in font sizes and degrees.
3. `text_drawing.rs` copies or resamples the glyphs' pictures where they go, blurs the
   shadow and the glow from them at a half to an eighth of the size, and mixes the
   layers row by row. The picture grows equally on both sides when letters fly outside.

What moves the whole picture (a fade, a zoom, a drift) is a `LayerMotion` instead: the
renderers move the picture and nothing is drawn again.

Measured on the owner's laptop (Core Ultra 9 185H) on 2026-12-22, release build, one
thread, while other builds kept the processor at 97 %: read these as upper bounds, not
as what a quiet computer does. A two-line title for a 1080 × 1920 canvas (Inter bold,
150 pixels, an outline of 8 and a soft shadow), the middle time of 60 frames, in two
sittings:

| Drawn again on every frame | Time per frame |
|---|---|
| Most letter, word and line animations and loops | 7 to 15 ms |
| `stretch` | 13 ms |
| `blur_by_letter` | 11 to 15 ms |
| `glow_pulse` (a title without a glow of its own) | 16 to 17 ms |
| `blur_in` | 21 ms |
| `glow_in` (a title without a glow of its own) | 30 to 36 ms |

The goal of well under 10 ms was not shown: `glow_in` and `blur_in` are clearly above
it, and the others need measuring again on a quiet computer, then on a phone. The
slowest ones are those with a wide blur.

Twelve template tiles of 320 × 180 take 33 to 34 ms together (45 to 143 ms the first
time). Fonts: making a `TextRasterizer` 0.4 to 13 ms, the first title 18 to 80 ms, the
first one in another bundled font 27 to 51 ms, looking for the computer's fonts (194
families) 125 ms, once. A small program held 5.1 MB before drawing, 8.5 MB after a title
in Inter and 21.9 MB after a title in each of the 34 families.

```powershell
cargo run --release -p kadr-engine --example text_contact_sheets -- <folder> --times
```

### Title styling (phase 8l)

Decision record 0090. Everything a style adds is drawn **on the CPU into the text's
picture** (`text_effects.rs`), so both renderers show the same pixels:

- **Effects** are computed from a coverage plane of the letters (how much of each
  pixel they cover) and painted under them, bottom to top: box, shadow, glow,
  outline, letters.
  - The outline is the exact Euclidean distance to the ink (Felzenszwalb and
    Huttenlocher), anti-aliased over one pixel.
  - The shadow and the glow blur the letters with their outline by three box
    blurs (close to a Gaussian, in a time that does not depend on the radius). The
    glow is brightened as `1 − (1 − blurred)^n`, with `n` growing with its strength:
    strong near the letters and fading smoothly, never a hard halo.
  - The box is a rounded rectangle around the lines, anti-aliased by its exact
    distance.
- The picture grows by the effects' reach **equally on both sides**, so its centre
  stays the letters' centre: adding a shadow never moves a title.
- **Bold** uses the font's own bold face, or its weight axis (Inter Variable reaches
  600 and more); otherwise the ink is thickened by a thirty-sixth of the font size on
  each side, with as much extra letter spacing so letters do not touch. **Italic**
  uses the italic face, otherwise `cosmic-text` slants the letters.
  `TextRasterizer::font_face_support` tells which happens.
- **Underline** follows the font's own position and thickness, joined across a line
  (but not under the spacing after its last letter).
- **Letter case** is applied when drawing; the words stay as typed.
- **Letter spacing** is `cosmic-text`'s, which also adds it after each line's last
  letter: the measured width leaves that out, so alignment is not shifted.
- Letters drawn in a half-transparent colour keep their transparency: `cosmic-text`'s
  `with_pixels` gives mask glyphs the colour's alpha unchanged, so
  `TextRasterizer::draw_glyph` multiplies it in (before phase 8l, a 50 % white
  title was drawn opaque).

### Subtitles

Subtitle cues use the same font system (`TextRasterizer::rasterize_subtitle`), with
their track's style:

- lines wrap at the style's widest line and are centred;
- `<i>` words are slanted (Inter has no italic face), `<b>` words bold; the track's
  italic, case and letter spacing apply to every word (phase 8l);
- an outline comes from an exact distance transform of the letters' ink, a box is
  drawn behind each line; a shadow and a glow are drawn as on titles, under the
  outline or over the box;
- the picture is placed on whole pixels at the style's margin, so both renderers
  copy it exactly.

Only the cues on screen keep their picture. See [subtitles.md](subtitles.md).

## Effects

### Order

Each pixel of a layer goes through these steps in this order, whatever the order of
the clip's effects list:

1. The frame is decoded (a stabilised clip's at the time of its camera path's sample,
   so that the analysis and the render decode the same frame).
2. Tracked blurs hide their areas in the raw source picture (`hide_regions`), so they
   stay on the face.
3. The stabilisation's correction and zoom move the picture inside the layer's window.
4. The window (the crop) is fitted, scaled, rotated and moved, keyframes included.
5. Transition motion moves the layer on the canvas.
6. The picture is sampled (bilinear interpolation), and sharpened.
7. The chroma key makes the screen's colour transparent and removes its spill.
8. Colour adjustments, in list order, then the LUT.
9. The vignette darkens the window's corners.
10. Opacity, then the blend mode with the canvas below.

Steps 3 to 5 are one affine map from canvas pixels to source pixels. Steps 6 to 10
are decision record 0108; the same order runs in `layers.wgsl` and on the CPU
(`picture_effects.rs`, `color_adjustment.rs`, `color_lookup_table.rs`,
`blend_modes.rs`).

### Colour adjustment

Exposure, contrast, highlights and shadows, saturation, hue, temperature and tint,
applied to each layer after its picture is sampled and keyed and before the LUT, with
the same formula on both renderers (`color_adjustment.rs` and `adjust_color` in
`layers.wgsl`), on colours from 0 to 1:

1. exposure: multiply by 2^stops;
2. contrast: stretch around mid-grey (0.5);
3. highlights and shadows: add `0.25 × shift × w(Y)` to every channel, `w` peaking
   at 1 in the light (Y = 2/3) or dark (Y = 1/3) tones and zero at black and white;
4. saturation: move away from (or towards) the pixel's BT.709 brightness;
5. hue: turn the BT.709 chroma (Cb, Cr) around grey by the angle, keeping Y;
6. temperature: add red and remove blue (×0.1 at +1), or the reverse;
7. tint: remove green and add half as much red and blue (×0.1 at +1, magenta), or
   the reverse;
8. clamp to 0–1.

On the GPU each adjustment is three uniform rows: `[2^stops, contrast, saturation,
temperature]`, `[tint, cos hue, sin hue, 0]`, `[shadows, highlights, 0, 0]`.

A layer takes up to four adjustments, in order; the export report mentions any
further ones it ignored.

### Colour LUTs

A colour LUT gives a clip the look of a `.cube` file (decision record 0052). The
code is in `color_lookup_table.rs`, and `look_up_color` in `layers.wgsl`.

- **Order.** Tracked blurs hide their areas in the source picture first. Then come
  the colour adjustments, in list order, and then the LUT, whatever the order of the
  clip's effects list. One LUT per layer (`MAXIMUM_COLOR_LUTS_PER_LAYER`); the export
  report mentions any further one it ignored.
- **Colours.** The LUT reads the same values as the colour adjustments:
  gamma-encoded, full-range R'G'B' from 0 to 1, after the YUV → RGB conversion, never
  linearised. That is what Rec.709 LUTs expect. LUTs made for log footage (S-Log,
  V-Log…) only look right on log footage.
- **Domain.** Each channel is placed in the file's domain (`DOMAIN_MIN` /
  `DOMAIN_MAX`, or Resolve's `LUT_*_INPUT_RANGE`, 0 to 1 by default), then clamped to
  it.
- **Interpolation.** 3D tables are interpolated trilinearly between the 8 nearest
  colours (red, then green, then blue). 1D tables are interpolated linearly in each
  channel's curve.
- **Strength.** The result is mixed with the colour before the LUT
  (`mix(input, looked_up, strength)`), then clamped to 0–1. A strength of 0 draws
  nothing different, and such a layer may still be passed through untouched.
- **Limits.** 3D sizes run from 2 to 65 and 1D sizes from 2 to 65 536. Files holding
  both a 1D shaper and a 3D cube are refused with a message. Errors give line numbers
  and never quote the file's lines.
- **On the GPU,** a table is an `Rgba32Float` 3D texture at binding 5. A 1D table
  wraps onto rows 256 texels wide.
  - The shader reads it with `textureLoad` and interpolates by hand in the CPU's
    order. `Rgba32Float` is not filterable without the `FLOAT32_FILTERABLE`
    feature, which WARP lacks.
  - Textures are kept by the table's fingerprint while frames use them.
  - Layers without a LUT get a 1×1×1 placeholder. A 65³ table weighs 4.4 MB.
- **Reading files** is the engine's job (`kadr_engine::color_grading`):
  - files over 32 MB are refused before being read;
  - the frame composer keeps the tables it read, by file, and reads one again when
    its modification time or length changes (a look exported again shows on the
    next preview frame);
  - failures are kept too, so a missing file is not looked for on every frame;
  - a LUT that cannot be read is **skipped**: the clip is drawn without its look,
    and the export report names the clip, the effect and the file.
- **Single pictures.** The timeline's pictures (`get_frame` without a clip) show
  LUTs. A clip's own source picture (`clip_pictures_at`) shows the picture before
  colour.

### Kadr's own looks

Twelve looks need no file (decision record 0158). They are ordinary LUTs, whose tables
`kadr_engine::built_in_looks` computes from a few figures: a 33 × 33 × 33 cube each, a
few milliseconds the first time, then kept.

- **By their name.** The project names `kadr-look-<id>.cube`, in the looks folder of the
  app that chose it. When that file is there it is read like any other; when it is
  gone, `load_color_lookup_table` computes the table: neither skipped nor in the
  export's warnings. File and table hold the same numbers (five decimals).
- **What a look does,** in order: a tone curve on each channel; the colour split into
  brightness and chroma; one range of hues treated apart (greens, or skin); the
  saturation; a tint for the shadows, the mid tones and the highlights. A colour that
  no longer exists goes back towards grey, never cut channel by channel.
- **Rules held by tests:** a grey ramp never visibly goes down (a twentieth of a level
  at most); the black and white looks have no colour, and greys nearly stay as they
  are (0.02) in *golden skin* and *forest*; no step large enough to draw a band in a sky; skin stays red
  above green above blue. Never change the figures or the id of a look already
  released: projects made with it would change.
- **Judge by eye:** `cargo run --release -p kadr-engine --example look_contact_sheet --
  sheet.png face.jpg landscape.jpg …` draws every look on the pictures given, `--full`
  at 100 %.
- **The tiles** (`kadr_engine::look_tiles`): the frame the clip shows at a moment, read
  from its proxy when it is ready, else small as the preview reads it, with its blurs,
  crop, mirroring and colour adjustments, then with each look; 240 pixels on the longer
  side.

### Sharpening, chroma key and vignette

One of each per clip (`EffectKind::Sharpen`, `ChromaKey`, `Vignette`), in
`picture_effects.rs` and `layers.wgsl` (`shaded`, `keyed`):

- **Sharpening** (an unsharp mask on brightness): the difference between the
  pixel's BT.709 brightness and the mean brightness of the four source pixels one
  pixel away is added, × 2 × amount, to every channel. Brightness only, so colours do
  not fringe and the key reads the same chroma.
- **Chroma key** (decision record 0107): opacity = `clamp((d − similarity) /
  softness)`, `d` the distance between the pixel's and the key's BT.709 (Cb, Cr);
  within `0.5 × spill_suppression` past that, the chroma along the key's direction is
  removed, keeping the brightness. The key colour is picked on the clip's source
  picture (`kadr_engine::still_frames::clip_color_around`, 5 × 5 pixels).
- **Vignette**: × `1 − amount × smoothstep(1 − softness, √2, d)`, `d` the distance from
  the window's centre with its edges' middles at 1 (its corners at √2). It follows the
  window: crop, position, scale, rotation.

### Background fill

A video or image smaller than the canvas can fill it (decision record 0106,
`background_fill.rs`): a layer of its own drawn just under the clip, sized to cover
the canvas (`LayerSizing::FillCanvas`), with the clip's crop, source correction and
transition motion, but not its position, scale, rotation, opacity, key, sharpening or
vignette. A blurred copy also gets the clip's colour adjustments and LUT; a colour is
drawn as chosen.

- A **blurred copy** is made once per frame on the CPU, small: the blur radius is
  `strength × 0.1 ×` the canvas's shorter side, the canvas is cut into cells of a
  third of it, each cell is the premultiplied average of up to 8 × 8 points of the
  clip's picture, and three box blurs of three cells follow. Both renderers draw that
  small picture enlarged, so they agree by construction. Under a one-pixel radius,
  the clip's own picture is drawn enlarged.
- A **colour** is a one-pixel opaque picture.
- When the clip is opaque (YUV, opacity 1, no key, normal blend) the fill gets the
  clip's window as `VisualLayer::covered_by` and is not drawn inside it (the GPU
  discards those pixels with half a pixel of overlap): a dissolving clip does not
  show its fill through itself. When that window covers the canvas, there is no fill
  layer at all.

### Tracked blur

A tracked blur hides an area of the **source picture**, before the picture is placed,
so it follows the face whatever the clip's position, scale or rotation, and both
renderers draw the same result.

- The area at a given source time is interpolated between the two nearest
  `RegionSample`s (the nearest one is kept before the first and after the last),
  grown by the effect's margin — by half as much again where the tracker was uncertain
  or lost the face: better to hide too much than to reveal it.
- Shapes: rectangle, or the ellipse inside it. The edge ramps over
  `edge_softness_in_pixels`, centred on the border.
- Styles: **gaussian blur** (three box blurs in a row, about σ = radius / 2, the same
  cost whatever the radius; pixels around the area are read so its edges blur
  naturally), **pixelate** (blocks aligned on the area's corner, each replaced by its
  average), **solid fill** (the colour converted into the picture's own colour space).
- YUV pictures are processed plane by plane (the colour planes at half size), RGBA
  pictures channel by channel with alpha untouched.
- The box blurs take eight lines at a time (`region_effects/box_blur.rs`), which the
  processor computes together, with the arithmetic of a plain loop: the bytes are the
  same, checked against that loop (`region_effects/plain_reference.rs`). One picture
  stays on one core; an export hides the regions of several frames at once (decision
  record [0075](decisions/0075-exports-on-several-threads.md)).
- A tracked blur without any region yet is reported by the export (tracking itself
  arrives in phase 4).

### Stabilisation: the source correction

A stabilisation moves the source picture inside its layer's window to cancel the
camera's shake. The renderer only receives the result for one frame: a
`SourceCorrection` in the layer's `LayerPlacement`, which the engine computes from the
effect's measured camera path at the frame's source time.

- **What it is.** A shift, a clockwise rotation (y down) and an enlargement around the
  **picture's centre**, in the decoded picture's pixels: source point v is drawn at
  C + s·R(r)·(v − C) + t. `SourceCorrection::IDENTITY` changes nothing; texts always
  have it.
- **The crop is a window on the steadied picture.** The correction is centred on the
  picture, never on the crop, so it does not depend on the crop. The window, its fit,
  scale, rotation and position, and transitions stay where they are: only the picture
  moves under them. (`LayerMotion` would move the whole layer, borders included.)
- **One map on both renderers.** `LayerGeometry` keeps the inverse of the correction as
  `window_to_source`, an affine map in SVG order.
  - CPU: `source_point_for` tests the window point against the crop, then returns the
    source point that `window_to_source` gives for it.
  - GPU: the quad does not change; its four texture coordinates are the crop's corners
    moved through `window_to_source`. The canvas-to-source map is affine and w = 1, so
    interpolating them over the quad's two triangles reproduces it exactly. The
    shaders, the uniforms and the sampler do not change, and the YUV colour planes use
    the same normalised coordinates.
- **Edges.** A corrected layer may read any pixel of the picture, not only its crop.
  Points beyond the picture repeat its edge pixels: the GPU's clamp-to-edge sampler
  does it, and the CPU clamps its bilinear neighbours to the whole picture (to the
  crop's pixels without a correction). The stabilisation's zoom normally keeps such
  points out of view.
- **Shortcuts.** A correction other than the identity turns off the pass-through and
  the CPU's one-to-one copy (`maps_pixels_one_to_one`), as colour effects do through
  `changes_colors`.
- **Overlays.** `LayerPlacement::source_to_canvas_mapping` includes the correction, so
  the boxes and pointer positions drawn over a clip follow the steadied picture. Its
  `visible_source` becomes the bounding box of the source area seen through the window
  (turned when the correction turns), kept inside the picture.

## Transitions and text animations

Three transitions (fade, slide, zoom) and the text animations (fade, slide, pop,
type-on, word by word) need no shader of their own: they only change a layer's
opacity, position and scale (`LayerMotion`, from `transitions.rs`), and type-on
texts are rasterised with part of their letters. During a transition the clip
touching the edge is drawn underneath, its picture continuing past its cut. Details:
[transitions-and-text-animations.md](transitions-and-text-animations.md).

### Combined transitions

The thirty other transitions mix two whole pictures (decision record 0154).
`FrameRenderer::render_frame_with_transitions` takes the layers and, for each such
transition, a `LayerTransition`: which layers it covers, how many of them belong to
the leaving side, and a `CombinedMoment` (the style and how far it is). It then:

1. draws the leaving layers on a transparent canvas-sized picture with premultiplied
   alpha, and the arriving ones on another, exactly as they are drawn on the canvas
   (tracked blurs, colours and keys included);
2. for the styles that read reduced copies (blurs, pixelate, shrink…), makes the
   levels of each side, each half the size of the one before
   (`gpu/reduced_sides.wgsl`, `transition_combining/sides.rs`);
3. runs `combine` for every pixel and lays the result over the canvas, in the clip's
   blend mode (the leaving clip's in the first half, the arriving one's in the
   second).

`transition_combining/combine.rs` is the reference and `gpu/transitions.wgsl` the
same functions with the same names and constants: change both together. Blurs read a
fixed number of points (12 on a disc, 14 along a line or an arc) in the level whose
pixels are as large as the space between two points, so their cost does not depend on
their size. Noise comes from an integer hash (`hash`), the same on every processor.

No shortcut that copies a picture untouched is taken during a transition
(`pass_through_frame` and the composer's `is_drawn_as_it_is`).

To look at every style, or to measure them:

```powershell
cargo run --release -p kadr-render --example transition_gallery -- sheet transitions.png
cargo run --release -p kadr-render --example transition_gallery -- times
```

Measured on the laptop (Core Ultra 9 185H, Intel Arc, 2026-12-22): one frame halfway
through the transition, where the blurs are the longest, the fastest of fifteen, with
the picture read back. It is one sitting, while other builds kept the computer busy:
read every number as an upper bound, and do not rank close styles by them, above all
on the CPU, whose work is spread over every core. Earlier sittings, which took the
middle frame of fifteen, gave the same style up to five times apart on both.
Measure again on a quiet computer before optimising. No phone has been measured.

| Style | CPU 720p | CPU 1080p | GPU 720p | GPU 1080p |
|---|---|---|---|---|
| fade | 132.9 ms | 115.7 ms | 1.9 ms | 5.7 ms |
| dip to black | 108.4 ms | 207.9 ms | 3.3 ms | 7.7 ms |
| dip to white | 170.1 ms | 461.5 ms | 3.2 ms | 7.3 ms |
| slide | 133.5 ms | 323.5 ms | 2.1 ms | 10.3 ms |
| zoom | 244.3 ms | 184.7 ms | 1.9 ms | 5.1 ms |
| cover | 177.9 ms | 176.0 ms | 2.5 ms | 5.5 ms |
| reveal | 60.3 ms | 257.3 ms | 4.1 ms | 8.7 ms |
| stretch | 167.1 ms | 338.5 ms | 2.9 ms | 6.4 ms |
| spin | 646.2 ms | 1916.4 ms | 4.7 ms | 14.8 ms |
| shrink | 399.1 ms | 521.3 ms | 3.6 ms | 6.7 ms |
| blur dissolve | 485.6 ms | 1267.9 ms | 4.3 ms | 10.3 ms |
| zoom blur | 997.5 ms | 1882.7 ms | 4.3 ms | 9.4 ms |
| whip pan | 655.0 ms | 810.6 ms | 4.0 ms | 14.9 ms |
| white flash | 66.9 ms | 440.6 ms | 2.4 ms | 7.8 ms |
| light fade | 800.1 ms | 1123.4 ms | 5.3 ms | 9.9 ms |
| film burn | 225.9 ms | 652.7 ms | 4.5 ms | 6.2 ms |
| wipe | 170.0 ms | 320.8 ms | 2.6 ms | 6.1 ms |
| diagonal wipe | 185.4 ms | 138.0 ms | 2.5 ms | 4.9 ms |
| circle opening | 197.7 ms | 288.0 ms | 2.5 ms | 6.6 ms |
| circle closing | 140.2 ms | 283.8 ms | 2.3 ms | 5.0 ms |
| diamond | 136.1 ms | 206.7 ms | 3.6 ms | 6.2 ms |
| clock wipe | 152.8 ms | 331.9 ms | 2.3 ms | 5.7 ms |
| blinds | 60.8 ms | 368.3 ms | 2.6 ms | 5.6 ms |
| split doors | 91.7 ms | 267.8 ms | 2.6 ms | 6.3 ms |
| slices | 357.4 ms | 311.3 ms | 3.1 ms | 7.6 ms |
| blink | 829.5 ms | 922.3 ms | 4.6 ms | 12.7 ms |
| pixelate | 483.7 ms | 1473.0 ms | 3.8 ms | 7.0 ms |
| glitch | 356.9 ms | 553.1 ms | 2.6 ms | 10.5 ms |
| noise dissolve | 340.5 ms | 468.2 ms | 2.6 ms | 8.9 ms |
| vapour wipe | 385.2 ms | 452.1 ms | 2.5 ms | 6.8 ms |
| wave | 217.1 ms | 278.7 ms | 2.5 ms | 6.4 ms |
| heat haze | 299.9 ms | 579.0 ms | 3.6 ms | 8.1 ms |
| shake | 217.3 ms | 597.9 ms | 2.9 ms | 5.9 ms |

## GPU matches CPU

`crates/kadr-render/tests/gpu_matches_cpu.rs` renders the same scenes on both and
compares the Y, U and V planes: mean difference under 1.5 and fewer than 2 % of values
off by more than 10. Scenes include colour adjustments, colour LUTs, dissolves, pushes,
zooms, animated texts, a title with every style effect at once, subtitles with an
outline or a box, a shadow and a glow, stabilised videos, every blend mode (a blended
layer between normal ones), two chroma keys, sharpening and a vignette on a transformed
layer, tint, hue, highlights and shadows, the four kinds of background fill, a clip
dissolving in over its own fill, and every combined transition (at seven moments, two
for the other directions) alone and between other layers. Two stricter tests draw a
smooth RGBA gradient of the canvas size with a LUT, one of them stabilised, and allow a
difference of at most 2. Remaining differences are expected: the GPU interpolates
colour planes smoothly where the CPU reuses each 2×2 block's colour, and the edges of
rotated layers round differently.

On a real export (17 s, four sources of different sizes and frame rates), the GPU and
CPU files differ by a PSNR of 47 dB on average (52 dB on brightness): invisible.

### Running the GPU tests without a GPU

| Variable | Effect |
|---|---|
| `KADR_GPU_ADAPTER=software` | Use the software adapter: WARP on Windows, lavapipe on Linux (`mesa-vulkan-drivers`) |
| `KADR_REQUIRE_GPU=1` | A missing GPU fails the GPU tests instead of skipping them |

CI sets both on Windows and Linux. On macOS the tests use Metal when available and
are skipped otherwise.

## Performance

Benchmarks (`cargo bench -p kadr-render`), median time per frame on the owner's laptop
(Intel Core Ultra 9 185H, Intel Arc, Vulkan), uploads and read-back included:

| Scene | CPU | GPU |
|---|---|---|
| 720p video scaled to 1080p | 51 ms | **10 ms** |
| Same, with a rotated semi-transparent logo | 257 ms | **15 ms** |
| 720p video scaled to 4K | 295 ms | **25 ms** |
| Same, with the logo, 4K | 266 ms | **37 ms** |

Real exports from the command line (release build, Intel Quick Sync encoder):

| Project | Phase 2 | Phase 3a, CPU | Phase 3a, GPU |
|---|---|---|---|
| 20 s of 1080p, one video at canvas size | 0.5–1.2× real time | 2.7× (pass-through) | 2.1× (pass-through) |
| 17 s, four sources of different sizes | 0.6–1.6× | 0.6× | **1.6×** |

The laptop's power state changes these numbers by up to 2–3× between runs; compare
within one table.

Exports since decision record [0075](decisions/0075-exports-on-several-threads.md)
(December 2026) go through several threads: its tables compare them with the ones
before.

Preview frames of a 4K video (20 s, on a 4K canvas, shown 1280 × 720; release build,
medians, measured while other builds ran), from the original and from its proxy
(decision record [0055](decisions/0055-automatic-proxies-for-heavy-videos.md), full
tables there):

| Source | Playback, original | Playback, proxy | Scrubbing, original | Scrubbing, proxy |
|---|---|---|---|---|
| H.264, 60 Mbit/s | 58.7 ms | 6.4 ms | 1 597 ms | 13.4 ms |
| HEVC Main 10, 51 Mbit/s | 61.2 ms | 6.2 ms | 1 388 ms | 19.3 ms |

The preview composes a large canvas at a half or a quarter of its size when that
still covers the panel (a lone canvas-sized video is taken as it is): with a proxy on
a 4K canvas, composing and shrinking the full canvas had become the slowest step
(59 ms per frame).

## Known limits

- Large downscales (4K into 1080p) use plain bilinear sampling (possible aliasing);
  mipmaps are future work.
- Hardware decoding is not used yet: decoding 1080p H.264 on the CPU takes about 1 ms
  per frame, so it is not the bottleneck. 4K HEVC 10-bit takes about 20–35 ms; the
  preview reads proxies of such videos instead (decision record 0055). Hardware
  decoding becomes interesting with zero-copy GPU interop (see decision record 0006).
- Tracked blurs run on the CPU (on the hidden area only, plus one copy of the source
  picture per frame); moving them to the GPU is possible if they ever cost too much.
- A picture is copied to the GPU, and a frame back from it, by the processor (about
  5 ms for a 4K picture). Decoding, drawing and compressing on the GPU without leaving
  it is future work (decision record 0075, option 4).
