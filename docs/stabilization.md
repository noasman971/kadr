# Video stabilisation

Kadr steadies a shaky clip (a phone held by hand, filmed while walking) with classic
computer vision: no neural network, no model file. It measures how the camera moved
from each frame to the next, smooths that motion, and moves each frame to follow the
smooth motion instead, enlarging the picture just enough to keep the moving edges
outside the frame. The choices are recorded in
[decision 0053](decisions/0053-stabilization-from-a-stored-camera-path.md).

## From a clip to a steady picture

```mermaid
flowchart LR
    clip[What the clip shows,<br/>handles included,<br/>plus 1 s each side] -->|decode, shrink to ~640 px| motion[camera_motion:<br/>motion between frames]
    motion -->|compose| path[Camera path<br/>one sample per frame]
    path -->|stored in the effect| project[Project]
    project -->|each drawn frame| smooth[camera_path:<br/>smoothed path, correction]
    smooth -->|SourceCorrection| render[kadr-render:<br/>picture moved in its window]
```

1. **Analysis** (`kadr_engine::stabilization::analyse_camera_path`, in the
   background). The part of the file the clip shows, with the handles the
   transitions of the clips touching it show past its cuts (steadied like the clip),
   plus a second on each side (clamped to the file), is decoded once, in order, each frame shrunk to about 640 pixels wide as the
   blur's tracker does. `kadr_vision::camera_motion::CameraMotionEstimator` measures
   the motion from each frame to the next as a similarity (shift, roll, change of
   size about the picture's centre). The motions are composed into the camera's
   **path**: where the content of the first analysed frame is seen in each frame, in
   the file's pixels. Decoding, preparing the frames and following their points
   overlap on several threads ([Speed](#speed)).
2. **Storage.** The path goes into the clip's `Stabilization` effect as it was
   measured, one `CameraPathSample` per analysed frame (rounded to 0.01 px, 0.001°
   and 1e-5 of size), with the smoothing and the enlargement
   ([data-model.md](data-model.md)). It is never simplified: the small motions a
   tolerance would drop are the shake itself.
3. **Drawing.** For each frame drawn, `stabilization_correction_at` smooths the path
   around that frame (`kadr_vision::camera_path`), and works out the correction that
   moves the frame from the measured path onto the smoothed one. The renderer gets it
   as the layer's `SourceCorrection` ([rendering.md](rendering.md#stabilisation-the-source-correction)).
   Nothing is cached: the correction is a pure function of the effect, the source time
   and the decoded picture's size, so the preview jumps anywhere, a split or a trim
   changes nothing, and a new smoothing is instant.

## Measuring the motion between two frames

`crates/kadr-vision/src/camera_motion.rs` documents each step; in short:

1. **Points worth following.** A grid of 16 × 9 cells inside a 16-pixel border; in
   each cell, the pixel whose 7 × 7 structure tensor has the largest smallest
   eigenvalue (Shi and Tomasi, "Good Features to Track", 1994), kept when it is
   textured enough (half a grey level² per pixel, and 0.1 % of the frame's best
   cell: a very contrasted object must not remove the background's points).
   One point per cell spreads them over the picture, which makes the roll and the
   change of size measurable.
2. **Following them** by pyramidal Lucas-Kanade optical flow (Bouguet, 2001), from the
   previous frame's measured shift, then back: a point that does not return within a
   pixel of where it started is dropped (Kalal, Mikolajczyk and Matas, 2010).
3. **First guesses** that ignore what moves on its own: the points moving like the
   median shift, or like the previous frame's motion, within 1 pixel plus 0.7 %
   (strict) or 2 % (tolerant) of their distance to the centre. Each guess is
   refined (step 4) into a group agreeing on one motion. The largest group wins,
   unless one with nearly as many points (80 %) is spread wider: a camera's motion
   moves the whole picture, an object moving on its own a part of it.
4. **The best similarity** on those points, in closed form (Umeyama, 1991), refitted
   on the points it explains within 3 pixels, then within 1 pixel (they decide
   whether enough points agree: 8, and a quarter of those followed), then within
   half a pixel. That last fit is what makes the roll precise: points followed less
   precisely still land within a pixel and bend it. Points bunched together (spread
   under 15 % of the diagonal) only give a shift.
5. **Not measured** when too few points were followed, when the brightness histograms
   of the two frames share less than half (a cut: Swain and Ballard, 1991), or when
   the result is implausible for one frame (a roll over 5°, a change of size over
   5 %). When the points were followed but no similarity explains enough of them,
   their median shift is kept rather than nothing.

The camera's motion is the largest group's (or a nearly as large one spread wider):
a subject holding most of the frame's textured points becomes the reference.

## Smoothing and correcting

`crates/kadr-vision/src/camera_path.rs` documents the formulas; in short:

- **Runs.** A frame whose motion was not measured starts a new run; the smoothing
  never crosses one.
- **Gaussian smoothing** of the shift, the roll and the logarithm of the size, over
  **source** seconds (so a speed change does not change the correction), window
  ±3σ. σ is the effect's smoothing: 0.5 s by default, 0.1 to 10 s. At 0.5 s, shake
  at 1 Hz is cut to 0.7 %, a slow move at 0.05 Hz keeps 99.4 %.
- **Run ends** are continued by reflection about a line fitted on the run's end, so
  a steady pan is kept and the first and last half-second of a run keep no shake.
  Runs shorter than 6σ use a smaller σ.
- **Correction.** The frame is moved from the measured path P onto the smoothed path
  S: K = S ∘ P⁻¹.
- **Enlargement.** One value per effect: the largest any analysed frame needs to hide
  its moving edges, at most 1.2, stored in the effect and refitted when the smoothing
  changes (`stabilization_with_smoothing`). A frame whose correction would need more
  is corrected only partly: the largest fraction of it that keeps the edges hidden.
- **Proxies.** The shift is scaled by the decoded picture's width over the analysed
  one, so a proxy is steadied like the original.
- **Phone videos.** The path is measured on upright pictures (decision record 0070).
  A project saved before Kadr turned phone videos upright, and stabilised before it
  could be corrected (its video unreadable when it was opened), holds a path measured
  on lying pictures. Opening it with its video turns the path with the picture
  (`PictureOrientation::upright_stabilization`): shifts turned like the picture,
  turns reversed by a mirror. The enlargement stays: it is the same for a picture and
  its motion turned together.
- **Changing the smoothing during an analysis.** A new analysis of a stabilised clip
  keeps the smoothing the clip has when it ends, unless Claude asked for one.

## Which frame is drawn

A stabilised clip's frame is decoded at its **path sample's own time**
(`Stabilization::frame_time_for`), not at the moment the timeline maps to. The
analysis and the render then ask the decoder for the same time and get the same frame,
even in a phone's variable-frame-rate video, where a frame measured at one moment and
drawn from another would show a frame of shake. Outside the analysed range (a clip,
or a transition beside it, made longer since by more than the margin), frames are
drawn as they are, with the correction of the nearest analysed frame:
`kadr_engine::stabilization_covers_clip` (which looks at what the clip shows,
handles included) is then false, the inspector and Claude say so, and the export
warns.

## Using it

- **Desktop app**: the inspector's *Stabilise* section
  ([ux.md](ux.md#steadying-a-shaky-clip-phase-8d),
  [desktop-app.md](desktop-app.md#steadying-a-shaky-clip)).
- **Claude**: `stabilize_clip`, `get_stabilization_status`, `cancel_stabilization`
  ([mcp-server.md](mcp-server.md#steadying-a-shaky-clip)).
- **Command line**:

  ```powershell
  cargo run --release -p kadr-cli -- stabilize shaky.mp4 -o steady.mp4 --smoothing 0.5
  ```

  It prints the analysis speed, the enlargement, the largest correction and the
  moments not followed. `--save-project p.kadr` keeps the project, `--cpu` renders on
  the CPU.

## Benchmark

Synthetic scenes are not enough (the tracker's lesson, decision 0008): the benchmark
is an encoded 1080p video whose camera motion is known exactly.

```powershell
powershell -ExecutionPolicy Bypass -File scripts/generate-stabilization-benchmark.ps1
cargo run --release -p kadr-engine --example stabilize_video -- tests/fixtures/generated/stabilization/shaky_camera_1080p.mp4 > path.csv
python scripts/compare-stabilization-with-truth.py path.csv
```

The video: two 2560 × 1440 `mandelbrot` stills; a moving `testsrc2` box and a large
box crossing the picture from 20 to 24 s (things that move on their own); the camera
rolls (0.5° at 1.3 Hz plus 0.25° at 3.7 Hz), pans slowly and shakes (10, 6 and 3 px
at 2.3, 5.1 and 9.7 Hz horizontally, 8, 5 and 2 px vertically), looking through a
1920 × 1080 window; grain; 30 fps H.264; a 40 s shot then a 10 s shot of the other
still, so there is a hard cut at frame 1200. The script compares the measured path
with the true one, frame to frame, at the centre and the four corners, then what the
corrections leave of the shake, high-passed: minus a local quadratic fitted with
Gaussian weights (σ = 0.25 s). A plain Gaussian average does not follow the slow
pan's curve, and counted 0.42 px of it as shake, as much as everything the
stabilisation leaves.

Results at the default smoothing (0.5 s), in release. The desktop PC (RTX 4060,
2026-12-02) measured the final version; the laptop's column is the first complete
version, before the roll was fixed (2026-11-27), and its speed is for comparison
only.

| Check | Limit | Desktop PC | Laptop, first version |
|---|---|---|---|
| 1. Step error, mean (centre and corners) | 0.2 px | 0.081 px | 0.17 px |
| 1. Step error, 95th percentile | 0.5 px | 0.18 px | 0.72 px |
| 2. Roll error, 95th percentile | 0.02° | 0.008° | 0.035° |
| 3. The cut is seen; other frames not measured | 3 | yes; 0 | yes; 0 |
| 4. Shake left, RMS (filmed: 11.4 px) | 0.4 px, 5 % | 0.10 px, 0.9 % | 0.79 px, 6.3 % (old high-pass) |
| 5. Largest jump of the steadied picture | 1.5 px | 0.58 px | 8.6 px |
| 6. Enlargement; frames partly corrected | 1.08; 0 | 1.046; 0 | 1.047; 0 |
| 7. Analysis speed, decoding included | 60 frames/s | 75 frames/s (50 to 64 while another session compiled) | 70 frames/s |
| 8. `kadr-cli stabilize`, GPU against `--cpu` | 42 dB | 45.9 dB on average, 43.8 dB at the worst frame | not measured |
| 9. Shake measured in the steadied CPU export | 0.6 px | 0.10 px | not measured |

Checks 8 and 9 run the whole chain:

```powershell
cargo run --release -p kadr-cli -- stabilize shaky_camera_1080p.mp4 -o gpu.mp4
cargo run --release -p kadr-cli -- stabilize shaky_camera_1080p.mp4 -o cpu.mp4 --cpu
ffmpeg -i gpu.mp4 -i cpu.mp4 -lavfi psnr -f null -
cargo run --release -p kadr-engine --example stabilize_video -- cpu.mp4 > steady.csv
python scripts/compare-stabilization-with-truth.py --steadied steady.csv
```

What the benchmark taught, in order:

- The motion was measured to 0.04 px per frame at the centre, but the roll's 95th
  percentile was 0.033°: points followed less precisely still landed within the 1 px
  tolerance and bent it. A last fit on the points within half a pixel brought it to
  0.008°.
- While the large box crossed, 38 % of the points agreed on the camera's motion
  (the box's texture took the rest), under the 40 % then required: those frames
  fell back to a shift and the corners jumped by 4.5 px. Cells now keep their point
  down to 0.1 % of the best cell's texture (it was 1 %), and a quarter is enough.
- In the steadied export, the background stands still while the box crosses, and
  the box held slightly more points than the background: the analysis followed the
  box. The previous frame's motion is now a second seed, and of two groups nearly
  as large the wider wins.
- The script's Gaussian high-pass counted the slow pan's curve as 0.42 px of shake;
  it fits a local quadratic now.

## Speed

Only the comparison of two frames needs the one before it. Since 2026-12-25
(decision record 0079) the rest is done ahead, on other threads
(`crates/kadr-engine/src/stabilization/frame_motions.rs`): one decodes the pictures,
two make them ready (shrinking, histogram, smaller sizes, points worth following),
each taking every other picture, and one follows a part of the points for the calling
thread, which compares the frames in order. A processor that runs fewer than twelve
threads at once gets one thread to prepare and none to follow, and the video's decoder
starts half as many threads as the processor runs: the user goes on editing meanwhile,
and the preview needs the rest. The points go back in
their order into the fit and every sum keeps its own, so **the paths are the same to
the bit** as those of the program that did everything in turn.

Most of a frame's preparation was not arithmetic but memory: a new image of every
size for each frame, which the system hands out page by page. The frames now go back
to the threads that prepare them and are filled again
(`CameraMotionEstimator::take_spent_frame`, `CameraMotionFrame::refill`).

Measured on the owner's desktop PC (Intel i5-12400, 12 threads), release build, the
old and the new program in turn, three rounds, while other sessions compiled and kept
every core busy (the times are high, only the ratios count, and a program that starts
fewer threads gets a smaller share of such a processor):

| Video | Before | After | Times faster (lowest to highest) |
|---|---|---|---|
| Benchmark of the blur, 60 s of 1080p at 0.8 Mbit/s | 56.1 s | 8.9 s | 6.9 (5.1 to 7.2) |
| 60 s of 1080p at 20 Mbit/s | 64.6 s | 22.8 s | 2.8 (2.5 to 2.9) |
| The benchmark above, 50 s of 1080p at 58 Mbit/s | 52.5 s | 41.0 s | 1.3 (1.2 to 2.1) |
| 20 s of 4K H.264 at 60 Mbit/s | 38.6 s | 30.3 s | 1.1 (1.1 to 1.3) |
| 20 s of 4K HEVC in 10 bits at 50 Mbit/s | 35.1 s | 30.2 s | 1.2 (1.1 to 1.5) |

What is left is the decoding, which now has half of the processor: with every core for
the decoder, the last three videos were stabilised 3.0, 2.1 and 1.8 times faster than
before, but the preview's frames took half as long again on 12 threads and twice as long
on 4. With half, a preview frame took 42 ms in the middle beside the stabilisation of the
second video, against 44 beside the old program and 36 with neither; on 4 threads, 57 ms
against 48 and 37.

## Testing

- `kadr-vision`: `camera_motion.rs` and `camera_path.rs` unit tests;
  `tests/camera_motion_scenarios.rs` (pure shift, roll with its sign, change of size,
  all together, a third of the picture moving on its own, a uniform frame, a cut, a
  fast pan, noise) on `synthetic_scenes::ShakenCameraFrame`.
- `kadr-core`: lookups, validation (one stabilisation per clip, values in range, the
  path sorted and finite), commands revert exactly, a split shares the path, format
  5 files.
- `kadr-render`: a correction stops the one-to-one shortcut; the GPU and the CPU agree
  on stabilised videos (`tests/gpu_matches_cpu.rs`).
- `kadr-engine` (`tests/stabilization.rs`, an encoded shaky video): the path follows
  the known shake; a stabilised timeline barely moves when measured again; a split
  leaves both sides unchanged; half speed repeats each frame's correction; frames
  are decoded at their sample time; the overlay placement matches the picture; the
  export warnings; CPU and GPU pictures agree.
- `kadr-mcp` (`tests/stabilization.rs`), `kadr-cli` (arguments), the desktop back end
  (`stabilization_results.rs`).

## Limits and later steps

- Rolling-shutter wobble (the "jelly" of fast phone pans), parallax and motion blur
  are not modelled.
- A subject holding most of the frame's textured points (filling most of it, or
  far more textured than a plain background) becomes the reference.
- The enlargement is computed for the full picture: a vertical crop of a landscape
  video could do with less.
- Later: a tripod ("locked") mode with an L1 path (Grundmann, Kwatra and Essa, 2011),
  an enlargement set by the user, RANSAC with a preference for the background,
  following points in parallel, a compact path encoding (a format change), showing
  the moments not followed on the timeline, a "hold to compare" preview.
