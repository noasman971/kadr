# 0101. Animated GIFs written in Rust, the same on every platform, Android included

- Status: Accepted
- Date: 2026-12-10

## Context

Phase 8n exports the timeline, or a range of it, as an animated GIF: for a
reaction, a short loop, a demo in a chat or a README. A GIF has at most 256
colours per frame, no sound, delays in hundredths of a second, and grows very
large with size and frame rate, so it needs a good palette, a size limit and
frame rates suited to it.

The desktop backend is FFmpeg, which can write GIFs (`palettegen` +
`paletteuse` filters). Android has no GIF encoder at all, and its backend is
MediaCodec (decision record 0042). The brief asked for desktop first, and on
Android either a Rust route or a record saying it is desktop only.

## Options considered

1. **FFmpeg's GIF filters on the desktop, nothing on Android.** Good quality,
   but a second filter graph to drive, and a format missing on one platform.
2. **Rust, on every platform**: the `gif` crate writes the file, `color_quant`
   (NeuQuant) learns the palette, Kadr dithers. Pure Rust, small, already
   compiled for Android; the engine draws the frames, as for every export.

## Decision

Option 2. `kadr-engine` writes GIFs itself (`export/animated_gif.rs`,
`export/gif_palette.rs`), so Android exports GIFs exactly as the desktop does.

- **Size:** the GIF keeps the project's shape, its shorter side 240, 320
  (default) or 480 pixels; Claude may ask for any side from 64 to 480. Bigger
  GIFs are files of tens of megabytes: make a video instead.
- **Frame rate:** 10, 15 (default), 20 or 25 frames per second (1 to 50 for
  Claude). Delays are counted in hundredths of a second from the range's
  start, so 15 fps alternates 7, 6 and 7 hundredths without drifting.
- **Length:** the whole timeline or a range, at most 60 seconds.
- **Palette:** one palette of 255 colours for the whole GIF, learnt by NeuQuant
  from 16 frames spread over the range (at most a million pixels). A palette
  per frame would make colours shift from frame to frame.
- **Dithering:** ordered (Bayer 8 × 8), as `paletteuse`'s `dither=bayer`. Error
  diffusion looks finer on one picture, but makes still parts crawl, and then
  every frame differs.
- **Small files:** a frame writes only the rectangle that changed since the
  previous frame, its unchanged pixels transparent (index 255), with "keep"
  disposal; a frame that changes nothing lengthens the previous one. Ordered
  dithering keeps still parts identical, which makes this work.
- **Loops forever** (NETSCAPE2.0 block).
- The `gif` crate is used with `raii_no_panic`: without it, its encoder's `Drop`
  panics when writing the trailer fails (a full disk).

## Consequences

- No new native dependency; GIFs work wherever the engine runs.
- Quality is close to FFmpeg's `paletteuse` with Bayer dithering; FFmpeg's
  `sierra2_4a` error diffusion would look finer on gradients, at the cost of
  larger files. Changing the dithering means checking file sizes again.
- The app's size estimate uses a bytes-per-pixel-per-frame figure measured on a
  picture where every pixel changes every frame (`GIF_BYTES_PER_PIXEL_PER_FRAME`
  in `exportSizes.ts`, 0.6: FFmpeg's zooming `mandelbrot` source gave 0.58 at
  568 × 320 and 15 fps, 0.68 at 426 × 240 and 10 fps); a still camera makes
  smaller GIFs.
