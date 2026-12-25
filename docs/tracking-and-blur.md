# Tracking and blur

Kadr blurs a face (or a licence plate, a logo, a screen) through a whole clip from a
**single selection**, with **no AI**: no face detector, no neural network, no model
file. The user, or Claude looking at a frame through MCP, draws a box around what must
disappear; a classic tracking algorithm follows that box from frame to frame, and the
blur follows the box.

This document explains the tracker in `kadr-vision`: what it does on each frame, its
settings, how accurate and fast it is, and its limits. The analysis inside the engine
and the `kadr-cli blur` command are described at the end.

See also [decisions/0003](decisions/0003-face-blur-by-classic-tracking.md) (why classic
tracking), [decisions/0007](decisions/0007-scale-from-point-tracking.md) (how the
size is followed) and [decisions/0008](decisions/0008-anchor-tracking-to-the-selection.md)
(why the filter learns slowly and is anchored to the selection).

## From a selection to a blurred clip

1. The user selects a region on one frame of a clip.
2. The analysis tracks the region **forwards** to the end of the clip and **backwards**
   to its start, from that frame. Where the transition of a clip touching it shows
   this clip underneath, past its cut, the analysis goes on into those moments of
   the file (the "handles", see
   [transitions-and-text-animations.md](transitions-and-text-animations.md)).
3. Each frame gets a region and a confidence: **confident**, **uncertain** or **lost**.
4. The track is smoothed so that the blur does not shake.
5. The tracked regions are stored in the project (`TrackedBlur` samples, see
   [data-model.md](data-model.md)), so the analysis never runs twice for the same
   selection.
6. On export, the blur is drawn on every frame. An uncertain or lost region gets a
   wider margin: blurring too much is better than revealing a face.
7. The interface (phase 7) colours uncertain and lost ranges on the timeline, so that
   the user can correct them quickly.

## The tracker, frame by frame

```mermaid
flowchart TD
    frame[Video frame, Y plane] --> shrink[Shrink to about 640 px wide]
    shrink --> pyramid[Image pyramid: full, half, quarter… size]
    pyramid --> state{Lost?}
    state -- no --> flow[Optical flow on a grid of points<br/>motion and change of size]
    flow --> mosse[MOSSE correlation filter<br/>at the previous and the predicted position]
    mosse --> psr{Peak-to-sidelobe ratio}
    psr -- "≥ 12" --> anchor{Like the selection, nearby?}
    anchor -- "≥ 0.7" --> confident[Confident: pulled towards the selection's look,<br/>move, resize, learn]
    anchor -- "0.5 to 0.7" --> changed[Confident: move, resize, learn]
    anchor -- "< 0.5" --> suspect[Uncertain: drifted?<br/>search the selection further away, re-anchor if found]
    psr -- "7 to 12" --> uncertain[Uncertain: move, keep size, do not learn]
    psr -- "< 7, or 15 uncertain frames" --> lost[Lost: stay where last seen]
    state -- yes --> recover[Filter at the last position<br/>+ appearance search around it]
    recover -- "confirmed by the filter" --> found[Found again: uncertain]
    recover -- "not found" --> lost
```

### 1. A small grey image

The tracker only needs brightness, so it reads the video's Y plane as is, without any
colour conversion. Frames wider than 640 pixels are shrunk by an integer factor
(`shrink_factor_for_tracking`: 2 for 1280, 3 for 1920, 6 for 3840), each pixel being
the average of a block (`GreyImage::from_luma_shrunk`). Following a face needs no more
detail, and everything after this step is up to ten times cheaper.

The image is then put in a **pyramid**: half size, quarter size, and so on. Each
halving blurs gently first (weights 1, 3, 3, 1), so that details too fine for the
smaller image disappear instead of turning into false patterns. Large windows are read
from the smaller levels.

Coordinates: pixel `(column, row)` covers the square from `(column, row)` to
`(column + 1, row + 1)`, so shrinking an image by `k` divides every coordinate by `k`
exactly (`Region::in_shrunk_image`, `Region::in_full_size_image`).

### 2. Optical flow: motion and size

A 4 × 4 grid of points is laid over the middle of the region (from 20 % to 80 % of
each side) and each point is followed with **pyramidal Lucas-Kanade** optical flow
(Lucas and Kanade 1981, Bouguet 2001):

- the window of 15 × 15 pixels around a point should reappear in the new frame,
  shifted; repeated linear steps find the shift from the brightness slopes;
- the search starts from the region's motion in the previous frame (constant speed),
  on a coarse pyramid level, and is refined level after level. The coarsest level is
  limited so that the region still spans 16 pixels there: below that, the windows
  would mostly see the background, which does not move like the region;
- each point is followed back to the previous frame. If it does not return within one
  pixel of where it started, it was badly followed and is ignored (forward-backward
  error, Kalal et al. 2010).

The surviving points give two answers:

- **the motion**: the median of their motions, used to predict where to look for fast
  motions;
- **the change of size**: the median, over every pair of points, of how much their
  distance changed ("Median Flow", Kalal et al. 2010). A face coming 2 % closer makes
  every distance 2 % longer. The change is limited to 5 % per frame.

### 3. The MOSSE correlation filter: where is the region?

The filter (Bolme et al. 2010) finds the region in each new frame:

- **Window.** A square window twice as large as the region's longer side, centred on
  it, is resampled to 64 × 64 cells. The extra context lets the filter find the region
  after it moved.
- **Preprocessing.** The log of the brightness (lighting changes matter less), then a
  mean of 0 and a standard deviation of 1, then a cosine window fading the edges to
  zero (the Fourier transform treats the window as periodic).
- **Training.** The filter is the image whose correlation with the window gives a sharp
  gaussian peak at the centre. In the frequency domain this is one division per
  frequency: `H* = Σ G·F* / (Σ F·F* + λ)`. The first frame gives five training windows,
  slightly rotated (up to 6°), so that a tilting head is still recognised.
- **Detection.** On a new frame the window at the previous position (and at the
  predicted one, when the flow says the region moved at least two cells) is correlated
  with the filter. The response peaks where the region now is; the peak is refined
  between cells with a parabola.
- **Learning.** When the answer is confident, the filter is blended with the new
  window, to follow slow changes of appearance. The learning rate is **0.02**: the new
  frame weighs 2 %. Bolme et al. use 0.125, but on a real video that made the filter
  forget the selection within a few frames. Each small error of position was learnt as
  the new centre, the errors added up, and the region slid off the object by 2 to 4
  pixels per second while the PSR stayed high (see [Accuracy](#on-a-real-video)).
  KCF and DSST use 0.02 to 0.025.

### 4. How sure? The peak-to-sidelobe ratio

The **PSR** compares the peak with the rest of the response:
`(peak − mean) / standard deviation`, computed outside an 11 × 11 square around the
peak. A clear, unique match stands far above the rest; an obstacle in front of the face
flattens the response.

| PSR | State | What the tracker does |
|---|---|---|
| ≥ 12 | Confident | Moves the region, applies the measured size, learns the new appearance |
| 7 to 12 | Uncertain | Moves the region, keeps its size, learns nothing (it could be learning the obstacle) |
| < 7 | Lost | Keeps the region where it was last seen |

After 15 uncertain frames in a row, the region is considered lost.

### 5. Checking against the selection

A high PSR only says that the filter found what it learnt, and the filter keeps
learning. A slow learning rate makes drift slow, not impossible. The one reference that
cannot drift is the **user's selection**: its picture (16 cells along the longer side,
see below) never changes. On every confident frame:

1. The selection's picture is searched **close to the filter's answer**: up to 3 cells
   (about a fifth of the region) around it, at three sizes (4 % smaller, the same, 4 %
   larger). The best position and size are refined between cells and between sizes
   with parabolas.
2. Then, by how well it matches (normalised cross-correlation):

| Similarity | What it means | What the tracker does |
|---|---|---|
| ≥ 0.7 | The selection is there | Pulls the region **35 % of the way** towards where it matches best, then learns. A drift of position or size is corrected a little every frame and never builds up |
| 0.5 to 0.7 | It changed (a head turning, a new expression) | Keeps the filter's answer |
| < 0.5 | It does not look like the selection at all: the filter may have drifted onto something else | Searches the selection **further away**, up to 3 region sizes. If it matches there at **0.85** or more, the region jumps there and the filter starts afresh (re-anchoring). Either way the frame is **uncertain**, so the range is reported; the memorised recent appearance is not refreshed with what may be the wrong thing |

The thresholds come from the real-video benchmark below: while the tracker is on the
object (an error under a third of its width) the best similarity nearby stays above
0.65, with a median of 0.9; once it has slid off by more than half its width, the
median falls to 0.2.

### 6. Finding a lost region again

While lost, the region stays where it was last seen, and every frame:

1. The filter looks at the last position: the obstacle may simply have gone.
2. **Template matching** searches a wider area for the region's appearance, memorised
   while tracking was sure. Two pictures of 16 cells along the longer side are kept:
   the user's selection, and one refreshed every 10 confident frames. Each is slid over
   the area and compared by **normalised cross-correlation** (−1 to 1, insensitive to
   brightness and contrast). The area starts at one region size around the last
   position and grows by 0.1 region sizes per lost frame, up to 3.
3. A candidate with a similarity of at least 0.6 is only accepted if the filter
   confirms it there with a confident PSR. The region is then **uncertain** for that
   frame, and confident again from the next one if the filter agrees.

### 7. Smoothing without lag

The raw track jitters by a fraction of a pixel, which a blur would show as trembling.
`smooth_track` applies a **One Euro filter** (Casiez et al. 2012) to the centre and the
size. It is a low-pass filter whose cutoff rises with speed: strong smoothing when
still, little when moving fast.

- Values are measured in region sizes, so the same settings work at any resolution:
  1 Hz cutoff when still, plus 0.5 Hz per region size per second.
- The filter runs **forwards and backwards** and the two results are averaged. Their
  lags have opposite signs and cancel out: the blur is never late on a moving face.
- Both ends are padded with the straight line that best fits their first frames, so the
  filters have settled by the first real frame.
- Lost frames are left alone; each run of tracked frames is smoothed on its own.

## Settings

| Setting | Value | Where |
|---|---|---|
| Tracking image width | ≤ 640 px | `TRACKING_IMAGE_MAXIMUM_WIDTH_IN_PIXELS` |
| Smallest region side | 8 px in the tracking image (24 px in 1080p) | `MINIMUM_REGION_SIDE_IN_PIXELS` |
| Confident PSR | ≥ 12 | `CONFIDENT_PEAK_TO_SIDELOBE_RATIO` |
| Lost PSR | < 7 | `LOST_PEAK_TO_SIDELOBE_RATIO` |
| Uncertain frames before lost | 15 | `MAXIMUM_UNCERTAIN_FRAMES_IN_A_ROW` |
| Filter window | 2 × the region's longer side, 64 × 64 cells | `correlation_filter.rs` |
| Filter learning rate | 0.02 | `correlation_filter.rs` |
| Size change | ≤ 5 % per frame | `tracker.rs` |
| Optical flow | 4 × 4 points, 15 × 15 windows, up to pyramid level 3, 1 px round-trip error | `optical_flow.rs` |
| Recovery | similarity ≥ 0.6, search from 1 to 3 region sizes | `tracker.rs`, `template_matching.rs` |
| Anchor to the selection | ± 3 cells, sizes × 1/1.04, 1, 1.04; pulled 35 % of the way when similarity ≥ 0.7 | `tracker.rs` |
| Drift alarm | similarity < 0.5 near a confident answer; re-anchored when found at ≥ 0.85 within 3 region sizes | `tracker.rs` |
| Smoothing | 1 Hz + 0.5 Hz per region size per second, 1 s padding | `smoothing.rs` |

## Accuracy

### On synthetic scenes

`crates/kadr-vision/tests/tracking_scenarios.rs` tracks a textured ellipse over a
textured background (`synthetic_scenes`). The true position is known exactly in every
frame. Measured centre errors:

| Scenario | Frames | Mean error | Largest error | States |
|---|---|---|---|---|
| Steady motion, 2.5 px and 1.2 px per frame | 80 | 0.22 px | 0.39 px | all confident |
| The same, tracked backwards | 60 | 0.12 px | 0.27 px | all confident |
| Accelerating from 4 to 36 px per frame (640 × 360) | 20 | 0.13 px | 0.37 px | all confident |
| Coming closer, size × 1.8 | 80 | 0.23 px | 0.36 px | all confident, final size within 2 % |
| Moving away, size × 0.6 | 80 | 0.32 px | 0.57 px | all confident, final size within 2 % |
| Camera pan, background sliding 6 px per frame | 60 | 0.12 px | 0.23 px | all confident |
| Hidden for 15 frames behind an obstacle | 80 | 0.10 px | 0.43 px | lost on the first hidden frame, found again on the first visible one, confident on the next |
| Leaving the frame | 70 | — | — | uncertain at the edge, lost once out |

Run them with `cargo test -p kadr-vision --test tracking_scenarios -- --nocapture` to
see the numbers. `crates/kadr-engine/tests/region_tracking.rs` tracks the same kind of
scene encoded to H.264, forwards and backwards from the middle of the clip: largest
error 0.47 px.

### On a real video

Synthetic scenes are not enough: the first real video showed a drift that every
scenario missed. The benchmark is a 60-second 1080p video at 30 frames per second, a
200 × 240 test pattern (FFmpeg's `testsrc2`: colour bars, a running clock, moving
shapes) moving on a known path over a still, detailed Mandelbrot picture:

```powershell
powershell -ExecutionPolicy Bypass -File scripts/generate-tracking-benchmark.ps1
cargo run --release -p kadr-engine --example track_video -- `
    tests/fixtures/generated/tracking/moving_box_1080p.mp4 2.5 1360,576,200,240 > track.csv
python scripts/compare-tracking-with-truth.py track.csv
```

The selection is made at 2.5 s; the analysis runs forwards to the end and backwards to
the start, 1 800 frames. Errors are in the video's pixels (1080p). The first measure,
on the owner's laptop, gave a mean centre error of 218 px and a size error of 41 %; two
fixes (the size measured only from points moving with the region, the filter's window
weighted towards the region) brought it to about 120 px and 10 % there. The same
version measures 197 px and 24 % on the desktop's encode of the video, the starting
point of the table:

| Version | Mean centre error | Worst | Mean size error | States |
|---|---|---|---|---|
| Before (with both fixes above) | 197 px | 880 px | 24 % | all confident |
| + learning rate 0.02 instead of 0.125 | 4.4 px | 14 px | 18 % | 1 781 confident |
| + anchored to the selection (today) | **2.05 px** | **8.3 px** | **1.7 %** (worst 4.9 %) | all confident |

Before the fixes the region slid off the pattern by 2 to 4 pixels per second and
ended on the background, while the PSR said "confident" on every frame, up to 500 on
the still background. Today the error stays under 6 px at every point of the minute.
Decision record 0008 lists the other settings tried. On the drifting version, the drift
alarm alone flagged 95 % of the frames that were more than half a region off as
uncertain, and none of those within a quarter of a region.

## Speed

**Since 2026-12-25** (decision record 0079), another thread of each pass makes the
frames ready for its tracker, the optical flow reads its windows as grids, a lost region
is compared with its two known appearances in one pass over the area, and the backward
pass reads chunks of about 5 seconds (2 for a portrait video), each while the one before
is tracked. **The tracks are the same to the bit**, except in videos with open groups of
pictures, where a jump could give the frame after the one asked for: it no longer does
(decision record 0078), so their tracks may differ from an older Kadr's (by up to 1.8 px
on test videos).

The two decoders share the processor's threads, where each one used to start as many as
the processor runs. The user goes on editing meanwhile, and a preview frame takes about
as long as beside the analysis of before: 43 ms in the middle and 83 at 95 % beside a
1080p tracking, against 47 and 86.

Measured on the owner's desktop PC (Intel i5-12400, 12 threads), release build, the
program of before and this one in turn, four rounds, while other sessions compiled and
kept every core busy (the times are high, only the ratios count):

| Video | Selected at | Before | After | Times faster (lowest to highest) |
|---|---|---|---|---|
| The benchmark, 60 s of 1080p at 0.8 Mbit/s | 2.5 s | 15.4 s | 10.6 s | 1.5 (1.2 to 1.8) |
| The same | 55 s | 20.4 s | 11.8 s | 1.7 (1.6 to 2.0) |
| The same, a region that gets lost | 30 s | 10.8 s | 6.7 s | 1.6 (1.5 to 1.8) |
| 60 s of 1080p at 20 Mbit/s | 30 s | 14.1 s | 13.8 s | 1.0 (1.0 to 1.2) |
| 20 s of 4K H.264 at 60 Mbit/s | 10 s | 26.7 s | 19.8 s | 1.4 (1.3 to 1.4) |
| The same, a region that gets lost | 19 s | 57.3 s | 37.0 s | 1.8 (0.8 to 2.1) |
| 20 s of 4K HEVC in 10 bits at 50 Mbit/s | 19 s | 58.6 s | 48.8 s | 1.1 (1.1 to 1.4) |

With `cargo bench -p kadr-vision` in the same conditions (640 × 360 tracking images),
following a visible region went from 2.6 to 1.4 ms per frame, 1.0 on the tracker's
thread when another one makes the frame ready, and searching for a hidden one from 2.0
to 1.4 ms. Decoding is now the slowest part of nearly every video.

**Since 2026-12-17** (the owner found the analysis of a 74-second phone video
very slow), the analysis runs its passes, their decoding and the shrinking at the
same time, and the slowest steps were rewritten so that the compiler vectorises
them or the processor overlaps them: shrinking the Y plane (6.7 → 2.6 ms for 4K,
1.96 → 0.75 ms for 1080p), halving the pyramid's images (2.4 ms per 640 × 360
frame, now about 0.5 ms) and the wide search for a lost region (eight
neighbouring offsets computed together). **The results did not change by a bit**:
the tracks `track_video` writes are identical byte for byte, and unit tests compare
the new code with the old definitions exactly.

Measured on the owner's laptop (22 threads), release build, the old and the new
program alternating in the same sitting (other programs kept the processor 60 to
100 % busy, and the laptop's speed changed up to 7 times from one hour to the
next: compare only alternated runs):

| Video | Before | After |
|---|---|---|
| 74 s of 1280 × 720 at 30 fps, the face lost half of the time | 32 to 41 s | 11 to 14 s |
| 20 s of 3840 × 2160 at 60 fps (the owner's phone films so) | 45.5 s | 18.3 to 18.6 s |

On the 720p video the tracker was then the slowest part (the optical flow first);
in 4K, decoding and tracking took about as long as each other.

The numbers below are older: they show the steps before this work.

Measured on the owner's desktop PC (Intel i5-12400, 12 threads), release build, while
two other Kadr sessions were working (CPU 54 to 79 % busy before each measure): the
numbers vary by about 30 % from one run to the next.

**On the real 1080p benchmark** (`track_video`, see [Accuracy](#on-a-real-video)):
1 800 frames in 9.9 s, **182 frames per second**, decoding the H.264 video included.
A minute of 1080p at 30 frames per second is analysed in about 10 seconds.

**Per frame**, with `cargo bench -p kadr-vision` (640 × 360 tracking images):

| Step | Time per frame |
|---|---|
| Shrinking a 1920 × 1080 Y plane to 640 × 360 | 1.0 ms |
| Following a visible region (pyramid, flow, filter, anchor, learning) | 3.3 ms (300 frames per second) |
| Searching for a hidden region | 3.6 ms |
| The anchor to the selection (3 sizes, ± 3 cells), included in following | 0.05 ms |
| The wider search for the selection, on suspect frames only | 2.1 ms |

## Limits

What the tracker cannot do, and what happens then:

- **A long disappearance.** A face hidden while moving far away, or out of the frame for
  a while, may come back outside the search area (3 region sizes). It stays lost: the
  range is reported, and the user (or Claude) selects it again there.
- **A big change of appearance.** A head turning from front to profile changes the
  picture the filter knows. The filter learns slow changes; a fast turn may make the
  frame uncertain or lost. While the region looks nothing like the selection
  (similarity under 0.5), its frames are reported as uncertain even when the filter is
  sure, and the anchor cannot correct a drift: the filter alone follows it, drifting
  slowly. When the face turns back, the anchor pulls the region back if it is within
  about a fifth of its size, and the wider search finds it further away if it matches
  clearly. The thresholds were measured on a test pattern, not yet on real faces.
- **Something that looks the same.** Two similar objects crossing can make the filter
  jump to the wrong one. The PSR usually drops when they overlap, which marks the range
  as uncertain.
- **A selection made during fast motion.** The filter learns the region from the
  first frames: if the object already moves fast there, it may lose it within a
  second. On the benchmark's first frames (the pattern moving 10 px per frame,
  2026-12-21), a box with a 10 px margin was lost after 0.67 s and the exact box
  left 35 frames in 240 uncertain or lost; selected at 2.5 s, where it moves
  slowly, both boxes stayed confident throughout (2.2 px and 3.8 px mean error).
  The lost range is reported: select the face where it moves least, or correct it
  there.
- **Sudden jumps.** Steady fast motion is predicted. A sudden jump of more than about
  half the region's size in one frame (a camera cut) is not: the region is lost, then
  searched for around its last position.
- **Rotation in the image.** Small tilts (up to about 6°) are tolerated; the region
  itself stays an upright rectangle or ellipse.
- **Very small regions.** Below 8 pixels in the tracking image (24 pixels in 1080p)
  there is too little to follow: the selection is refused.

KCF (a kernelised correlation filter with gradient features) can replace MOSSE later if
real videos show the need; the rest of the pipeline would stay the same.

## Testing

- `synthetic_scenes` draws scenes from formulas, so every frame's truth is known.
- Unit tests cover each piece: the Fourier transforms, the pyramid, the filter's peak
  and PSR, optical flow (motion and zoom), template matching (including the anchor's
  search between cells and sizes), smoothing. Two tracker tests make the selection
  look like something else: a sure match that does not look like it is reported as
  uncertain, and the region is re-anchored where the selection is found nearby.
- `tests/tracking_scenarios.rs` checks the whole tracker on the scenarios above.
- **Measure every change of the tracker on the real-video benchmark** (see
  [Accuracy](#on-a-real-video)): synthetic scenes missed the drift entirely.
- `benches/track_region.rs` measures the speed.
- The vision code is optimised even in debug builds (`[profile.dev.package.kadr-vision]`
  in the workspace `Cargo.toml`), so `cargo test` stays quick.

## In the engine

`kadr_engine::region_tracking` runs the tracker on a clip:

```rust
let request = RegionTrackingRequest::for_clip(&project, clip_id, timeline_time, selection)?;
let report = track_region(&backend, &request, &mut on_progress, &cancellation)?;
let blur = report.tracked_blur_like(&TrackedBlur::with_default_style());
session.execute(AddEffect::new(clip_id, EffectKind::TrackedBlur(blur)))?;
```

- `RegionTrackingRequest::for_clip` finds the clip's video file, the part of it the
  clip shows (with the handles its neighbours' transitions show, inside the file),
  and the moment of the file shown at `timeline_time`, which may lie in a handle
  (`clip_geometry::clip_source_time_shown_at`): a face there is selected or
  corrected where it shows. Unsure stretches in the handles are reported where they
  show on the timeline (`clip_geometry::timeline_range_showing_source`), to Claude
  and in the app. The selection is in
  the file's pixels, origin at the top-left corner. Errors say what is wrong, with the
  selection and the file's own sizes:
  - an unknown clip (the error lists the existing ones);
  - not a video on a video track (a video placed on an audio track only gives its
    sound, so it is never drawn);
  - not on screen at that time;
  - a region outside the picture or too small (24 pixels in 1080p);
  - a region with no detail of its own, such as a flat caption plate.
- `track_region` decodes that part of the file and tracks **forwards** from the
  selected frame to the end and **backwards** to the start, both passes at the
  same time (`region_tracking/passes.rs`). Each pass has three threads: one decodes
  its frames, one makes them ready (shrunk, with their smaller sizes), one tracks.
  Each pass has its own decoder, since a video source is not `Send`. Decoders are
  fast forwards and slow backwards, so the backward pass reads long chunks forwards
  and hands each chunk over in reverse, reading the next one meanwhile. A chunk is
  bounded by the memory it takes (64 MiB, 32 on a phone, and 300 frames at most:
  145 frames of a 16:9 video, 64 of a portrait one, and half as many on a phone),
  and two at most are in memory. The two decoders share the processor's threads, so
  that the preview keeps its own share while the user goes on editing. The calling
  thread reports the progress every 50 ms (so `on_progress` needs not be `Send`),
  counting a frame for half once it is decoded and whole once it is tracked;
  `TrackingCancellation` stops every thread from another one, and a pass that
  fails stops the other.
- The track is smoothed, then turned into `RegionSample`s. A frame is dropped when the
  straight line between the samples around it gives its region within one pixel
  (the blur interpolates linearly between samples anyway). Frames where the
  confidence changes, and the user's selection, are always kept. A steady motion
  needs only a few samples; the report keeps every frame too (`frames`).
- `report.unsure_ranges` (and `TrackedBlur::unsure_ranges` on a saved project) lists
  the stretches where the tracker was uncertain or lost. What the timeline
  highlights and what Claude checks through MCP is
  `kadr_engine::tracked_blur_ranges_to_check`: those stretches, and, as lost, the
  frames the clip shows before the blur's first sample or after its last one (shown
  since the analysis, by a transition set or made longer beside the clip or the
  clip made longer), where the blur holds that sample's region. An unsure stretch
  reaching that sample is listed with them as one lost stretch; the app's tooltip
  then names both causes (`FramesNeverAnalysedView::Part` in `project_view.rs`).
- What a frame shows is `TrackedBlur::region_shown_at` (and `hidden_area_at`), given
  the video's frame rate: `region_at` on the frames the samples span (the last
  sample's frame up to its end), and on a frame before the first sample's or after
  the last one's, the nearest sample's region, **lost**. The preview draws that box
  dashed with ⚠, and the render (export, preview, Claude's pictures) hides it with
  the wider margin of lost frames, like a frame the tracker lost. An export warns
  about each blur that shows such frames, with where they are on the timeline; a
  transition change that shows more of them says so at once (Claude's transition
  tools, and the app's notification), from `kadr_engine::FramesNeverAnalysedByBlur`
  taken before and after it.
- `export_tracking_debug_video` writes the analysed part of the video with the tracked
  box drawn on every frame, blue for the selection, green, amber or red by
  confidence, with its state and PSR. It writes to a temporary file and only
  replaces the requested one when it is complete.

The samples are stored in the project's `TrackedBlur`, so the analysis never runs
twice for the same selection; exports only read them.

## Correcting a tracked blur

Where the tracker was unsure or wrong, the user (or Claude) redraws the region on one
frame and the tracking starts again from there:

```rust
let request =
    RegionTrackingRequest::for_correction(&project, clip_id, effect_id, timeline_time, region)?;
let report = track_region(&backend, &request, &mut on_progress, &cancellation)?;
let current = find_tracked_blur(&project, clip_id, effect_id)?;
let corrected = corrected_tracked_blur(current, &request, &report);
session.execute(ReplaceEffect::new(clip_id, effect_id, EffectKind::TrackedBlur(corrected)))?;
```

- **Anchors.** The first selection (`UserSelection`) and every correction
  (`ManualCorrection`) are frames where someone said where the region is. A
  correction is analysed forwards and backwards only **up to the nearest anchor on
  each side** (or the ends of what the clip shows): the rest of the track does not
  change, and an earlier correction is never undone by a later one.
- **Frame by frame, the surer answer wins.** Within that stretch, each frame keeps the
  old region unless the new analysis is surer there (confident beats uncertain, which
  beats lost). When both are as sure, the analysis started from the **nearer anchor**
  wins: near the correction the new one, near the selection the old one. A correction
  can only make the blur surer. Frames the old blur never analysed (before its first
  sample or after its last one, shown since by a transition beside the clip) have no
  old answer: they take the new analysis, however sure it is.
- The merged frames are simplified into samples like a first analysis; anchors are
  always kept as samples. The style, shape and margin stay unless the correction
  changes them.

A correction in a lost range after an obstacle typically turns everything after it
confident again, while the frames where the region was really hidden stay lost: the
blur keeps its widened margin there (`tests/region_tracking.rs`,
`a_correction_retracks_from_the_redrawn_region_up_to_the_selection`).

## From the command line

```powershell
kadr-cli blur interview.mp4 --at 2.5 --rect 420,180,160,200 -o blurred.mp4 --debug
```

- `--at`: the moment of the selection, in seconds from the start of the video.
- `--rect left,top,width,height`: the region at that moment, in the video's pixels.
- `--style blur|pixelate|fill`: how the region is hidden (default: blur).
- `--debug`: also writes `blurred.debug.mp4`, with the tracked box and the confidence.
- `--save-project edit.kadr`: also saves the project with the tracked blur.
- `--software-encoder`, `--fast`, `--cpu`: as for `render`.

It prints how many frames were confident, uncertain or lost, the speed, and the
ranges to check, by frame number and time ("check: frames 31 to 41, 1.034 s to
1.400 s (lost)").

- Outputs never replace the video being blurred, nor each other.
- `--at` must be inside the video.
- An odd last column or row is cropped (encoders need even sizes), so the rest of
  the picture is not resampled.
