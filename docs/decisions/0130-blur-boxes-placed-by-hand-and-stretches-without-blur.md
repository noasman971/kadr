# 0130. Blur boxes placed by hand, and stretches without blur

- Status: Accepted
- Date: 2026-12-17

## Context

A tracked blur follows a face with the classic tracker (decisions 0007 to
0009). Two things the owner asked for after blurring their own phone videos
(2026-12-17):

1. **See and change the blur by hand, like keyframes in CapCut**: where the
   box is at each moment, and move or resize it at one moment when the
   tracking is off, without starting the analysis again.
2. **Make the blur disappear when the face has left the picture.** The
   tracker then loses the region; a lost frame keeps the last place, with a
   wider margin, so the blur hangs where the face was. Better to hide too much
   than to reveal a face is the rule, but the owner knows the face is gone and
   wants the blur gone there.

What existed: the blur's samples (where the tracker put the region, every
frame it could not predict from its neighbours) and *corrections*: a box
redrawn on one frame, then the tracking started again from there up to the
nearest anchors (decision 0008). A correction re-tracks: it takes time, and it
can drift again.

## Options considered

For the boxes:

1. **Edit the samples themselves**: a box placed on a frame replaces that
   frame's sample. The samples are dense where the face moves (one every few
   frames), so a box changes one frame and the blur jumps back to the tracker
   on the next sample: a spike, not a fix. Removing it cannot give the
   tracker's answer back.
2. **Keyframes that replace the tracking between them**, as CapCut's: between
   two boxes placed by hand, the blur goes in a straight line. Predictable,
   but one box alone does nothing useful, and a face that moves between two
   boxes is left behind.
3. **Boxes that pin the tracked path**: on its frame the blur is exactly the
   box; around it, the tracked path is shifted by the difference between the
   box and the tracker's answer there, the shift going in a straight line from
   one pin to the next. The user's first selection and the corrections are pins
   with no shift (someone said the region was there). After the last pin the
   last shift stays (a drift corrected from there on), and before the first
   pin the first one. The tracker's samples are kept as they are.

For the end of the blur:

1. **A setting "when the face is lost: keep the blur / remove it"**. Lost
   frames also come from a hand passing in front of the face, or from frames
   the blur never analysed, where removing the blur reveals the face.
2. **Stretches without blur, chosen by the user**: from a moment, the blur
   hides nothing, until the user turns it back on. One click can make one such
   stretch from every stretch the tracker lost, so the common case is quick,
   and every stretch is visible and undoable.

## Decision

Boxes placed by hand pin the tracked path (option 3), and stretches without
blur are chosen by the user (option 2).

- `TrackedBlur` gets `hand_placed_boxes` (each a frame's start in source time
  and a region, in increasing time) and `off_stretches` (source-time stretches,
  start included, end excluded or open to the end of the file, in increasing
  time and never overlapping). Both are in **source time**, like the samples:
  a cut, a trim or a speed change keeps them on the same frames. File format
  13, with a migration that adds nothing.
- `TrackedBlur::region_at` stays the tracker's path (the correction merge
  compares with it). `region_shown_at`, which the preview draws and the render
  hides, applies the boxes: exactly the box on its frame (confident there),
  the shifted path elsewhere, with the tracker's confidence.
- `hidden_area_at` hides nothing inside a stretch without blur. The ranges to
  check leave those stretches out: there is nothing to check where nothing is
  hidden.
- A correction (re-tracking) keeps the boxes and stretches: a box keeps its
  place on its frame whatever the new path, since its shift is measured against
  the path when drawn.
- In the app: the blur's tab shows the box at the playhead (position and size,
  in the video's pixels) to type in, the boxes placed by hand to jump between
  or remove, *Remove the blur from here* / *Blur again from here*, and *Remove
  the blur where the face is lost*. Dragging a box on the preview offers
  *Place here* (a box placed by hand) beside *Follow from here* (a correction).
  Each is one undo step.

No angle: tracked blurs are upright ellipses or rectangles, and the render's
hidden areas too. A turned blur would need its own shape in both renderers.

## Consequences

- Fixing a drift is one drag and *Place here*, at once, without an analysis;
  a few boxes guide the blur through a stretch the tracker got wrong.
- A blur no longer hides "always more than less" everywhere: inside a stretch
  without blur it hides nothing, by the user's choice. The stretches are shown
  in the inspector and are undoable.
- Claude's tools still correct by re-tracking; they do not place boxes or
  stretches yet (`get_blur_status` leaves the stretches without blur out of
  the moments to check, as every interface does).
