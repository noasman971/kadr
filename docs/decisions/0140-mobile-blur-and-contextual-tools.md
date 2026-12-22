# 0140. Blur by tracking on the phone, and tools that follow the selection

- Status: Accepted
- Date: 2026-12-21

## Context

The owner asked (2026-12-21) for what the mobile editor lacks next to the
computer. The specification makes the face blur by tracking a requirement of
phase 9: the phone must blur faces with the same engine, by classic region
tracking, without a model file. The mobile editor (decisions 0047 and 0049)
could only cut, trim, delete, add automatic subtitles and export, and its
tools were three fixed buttons (split, play, delete).

On the computer the blur tool's background work lived in the desktop crate:
`tracking_job.rs` (one analysis at a time on its own thread, with its
progress) and `blur_results.rs` (the result added as one undo step, only to
the opening it started on and while the clip still shows what was
analysed), plus the start of an analysis in `commands/blur_commands.rs`. The
phone could not reach them.

This record also opens the block **0140–0159** for the mobile catch-up (phase
9's block, 0040–0049, is full).

## Decision

**The blur's background work moves into the shared editing layer**
(`kadr-app-backend`, like `speech_jobs` before it): `tracking_job.rs` and
`blur_results.rs` moved there, and what the desktop command did before
starting an analysis is now `blur_results::prepare_region_tracking` (the
request for a new blur or a correction, with the opening and the clip's
footage recorded), and what it did when the analysis ended is
`add_tracking_result`. The desktop re-exports both modules under their old
paths; its commands only lock its state and call them. The mobile app's
`blur_commands.rs` does the same with its own state: `get_clip_overlay`,
`start_region_tracking` and `cancel_region_tracking`, the analysis kept in
`MobileState::tracking` and stopped when a project is opened, created or
closed (`MobileState::stop_analyses`, called by `replace_project` after the project
is replaced).

**On the phone, the box is drawn with a finger on the preview.** An SVG lies
over the picture with the canvas's size as its `viewBox`, so it is fitted like
the frame. A finger draws a box, moves it from inside, or resizes it by one of
its four corners (no side handles: fingers are wide, and a corner within
22 CSS pixels, a 44 px target, is taken, but never more than 30 % of the box's
shorter side, or a small box could no longer be moved); a tap gives a square box a quarter of
the picture's shorter side around it. The geometry is the desktop's
(`$desktop/blur/sourceMapping`), the box stays in the source video's pixels.

**The tool's steps fit a phone held upright:**

- A clip without blur goes straight to drawing; a clip with blurs opens a
  sheet listing them: whether each hides the face here, how many moments to
  check, *Next moment to check*, *Correct here*, the look (blur, pixels,
  mask), the strength, the shape, *Delete*, then *New blur*.
- While a box is drawn or followed, a panel takes the tools' place instead of
  a sheet over the screen, so that the timeline stays within reach to find
  the frame where the face shows best. It says what to do, then *Follow* (or
  *Follow again* and *Only this frame* for a correction), then the progress
  and *Stop*.
- The moments to check are hatched bands along the clip's bottom on the
  touch timeline, taller and red where the face was lost, with a "!" where
  there is room: not only a colour.

**The tools follow the selection.** A row of tools at the bottom, which the
thumb scrolls when it outgrows the screen: with nothing selected, *Split*
and *Automatic subtitles*; with a clip, *Split*, *Blur* and *Delete*; with a
subtitle cue, *Split*, *Change the words* and *Delete*. Play moved beside the
time, under the preview. Later slices add their tools to this row (*Add*,
*Music*, *Text*, *Sound*, *Speed*, *Colour*, *Transition*…) and open each in a
sheet.

## Consequences

- The desktop runs on the same blur code as the phone: its tests stay where
  the code went (`kadr-app-backend`), and the desktop's commands have none of
  their own left.
- The phone blurs with MediaCodec's frames, the computer with FFmpeg's; both
  analyse the same upright pictures (decision 0070).
- A long analysis keeps the panel open until it ends or is stopped; the rest
  of the editor stays usable meanwhile, and a result that no longer fits (the
  clip cut, another project opened) is refused by the back end as on the
  computer.
- Blur boxes placed by hand (decision 0130) are reachable on the phone through
  *Only this frame*; stretches without blur and keyframes come with phase 9r.
