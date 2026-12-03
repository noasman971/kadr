# 0053. Video stabilisation: the measured camera path is stored, smoothed when the clip is drawn, and corrected inside a fixed enlargement

- Status: Accepted
- Date: 2026-12-02

## Context

The specification asks for video stabilisation in phase 8, with the same rule as the
face blur: classic computer vision, no neural network, no model file. A phone filmed
by hand or while walking shakes by 5 to 20 pixels from one frame to the next, and
rolls by a fraction of a degree. Steadying it means measuring how the camera moved,
smoothing that motion, and moving each frame to follow the smooth motion instead,
enlarging the picture so the moving edges stay outside the frame.

Constraints that shaped the choices:

- The editor is non-destructive: the user changes the smoothing, splits, trims or
  slows a clip after the analysis, and Claude does too. Measuring a minute of 1080p
  takes 15 to 30 s, so none of these edits may need a new analysis.
- The renderer is stateless per frame (`FrameComposer`, `clip_source_placement`
  for the desktop's blur overlay, the CPU and GPU compositors), and the preview
  jumps anywhere at any time.
- Phones film at a variable frame rate. An analysis that measured frame `i` and a
  render that decodes another frame at the same moment shows one frame of shake.
- Phase 8f (proxies) decodes smaller pictures for the preview.

## Options considered

1. **What the effect stores.**
   1. The finished correction per frame: fast to draw, but the smoothing is then
      fixed and a change of smoothing needs a new analysis.
   2. The motion from each frame to the next: compact, but every lookup sums from
      the start of a run, which forces a cache.
   3. The cumulative measured path, one sample per analysed frame, smoothed when a
      frame is drawn.
2. **Motion model.** Shift only (rigid): simplest, but zoom bob and roll stay. Full
   homography: corrects perspective, but unstable on a phone's few textured points
   and tends to warp. Similarity (shift, roll, size): what a hand-held camera mostly
   does.
3. **Point selection and fit.** A fixed grid of points; Shi–Tomasi points per cell;
   RANSAC; or a median seed followed by closed-form least squares (Umeyama) refitted
   on the points it explains.
4. **Smoothing.** A Gaussian over source time; an L1-optimal path with a corridor
   constraint (a solver); a Kalman filter.
5. **Enlargement.** Per frame (the picture breathes); a percentile of the frames'
   needs (clips the peaks); one fixed value per effect, fitted to the largest need.
6. **Which frame is drawn.** The frame the timeline maps to (the usual rule), or the
   frame the analysis measured nearest to it.
7. **Where the correction is applied.** Pre-warping the decoded pictures (a second
   resampling, CPU cost on the GPU path), or as part of the layer's mapping from the
   window to the source picture.

## Decision

- **The effect stores the cumulative measured path (1.3)**, never simplified, as
  `Arc<[CameraPathSample]>` (shift, roll and size relative to the path's first
  frame, and whether the motion into that frame was measured), with the smoothing
  in seconds and the fitted enlargement. A split shares the path; undo keeps it
  without copying. The correction of a frame is a pure function of the effect, the
  source time and the decoded picture's size: no cache anywhere.
- **Similarity model (2)**, measured and corrected.
- **Shi–Tomasi points, one per cell of a 16 × 9 grid, followed both ways by
  pyramidal Lucas-Kanade; seeds, then least squares (3).** Two seeds (the median
  shift and the previous frame's motion), each with a strict and a tolerant
  tolerance; a refit on the points within 3 px, then on those within 1 px (which
  decide whether enough agree), a last fit on those within half a pixel. The
  largest group wins, unless one with 80 % of its points is spread wider. Bunched
  points give a shift only. A frame whose brightness histogram shares less
  than half with the previous one is a cut: the motion is "not measured" there and
  the smoothing restarts. The steps are documented in `kadr-vision`'s
  `camera_motion.rs`.
- **A Gaussian over source seconds, run by run (4)**, default 0.5 s, from 0.1 to
  10 s. The ends of a run are continued by reflection about a line fitted on the
  run's end, so a steady pan is kept and the ends keep no shake (`camera_path.rs`).
  Source time, not timeline time: a speed change does not change the correction.
- **One fixed enlargement per effect (5.3)**, the largest any analysed frame needs,
  at most 1.2, computed by the engine and stored. A frame whose correction would
  need more is corrected only partly (the largest fraction that hides the edges).
  It depends on the whole analysed path, not on the clip's range, so a split or a
  trim never changes it.
- **A stabilised clip's frame is decoded at its path sample's time (6.2)**
  (`Stabilization::frame_time_for`): the analysis and the render ask the decoder
  for the same time, so they get the same frame, variable frame rate included.
- **The correction is part of the layer's mapping (7.2)**: a `SourceCorrection`
  (shift, rotation, size about the picture's centre) in `LayerPlacement`, folded
  into the window-to-source map. The GPU warps the texture corners (no shader
  change); the CPU warps the source point. The crop is a window on the steadied
  picture. The shift is scaled by the decoded picture's width over the analysed
  one, so proxies are steadied the same way.
- The analysis covers the clip's source range plus 1 s on each side, so the clip's
  own edges are inside a run, and small later trims stay analysed.
- At most one stabilisation per clip (`validation.rs`). No new edit command:
  `AddEffect`, `ReplaceEffect`, `SetEffectEnabled` and `RemoveEffect` cover it.

## Consequences

- Changing the smoothing is instant in the app and for Claude
  (`stabilization_with_smoothing` refits the enlargement from the stored path).
- A project file grows by about 200 bytes per analysed frame, as readable JSON (a
  minute at 30 fps: about 400 KB). Samples are rounded to 0.01 px, 0.001° and 1e-5
  of size. A more compact form would be a format change of its own.
- A clip made longer than its analysis shows its new frames unsteadied: the export
  warns, the inspector and `get_stabilization_status` say so, and *Analyse again*
  measures the new range.
- A stabilised canvas-sized video loses the pass-through shortcut: it costs what
  any scaled layer costs.
- The correction's accuracy is limited by the motion measurement: on the benchmark
  (`scripts/generate-stabilization-benchmark.ps1`), 0.1 px of the 11.4 px of shake
  is left, corners included. See `docs/stabilization.md` for the numbers and what
  to measure before changing the constants.
- Rolling-shutter wobble, parallax and motion blur are not modelled. A subject
  holding most of the frame's textured points becomes the reference.
