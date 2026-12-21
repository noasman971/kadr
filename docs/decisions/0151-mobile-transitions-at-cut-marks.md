# 0151. Transitions on the phone, from marks on the cuts

- Status: Accepted
- Date: 2026-12-21

## Context

Slice 9o of the mobile catch-up (decision 0140) brings transitions to the
phone. On the computer they are set in the inspector's Transitions part:
each edge of the selected clip, with *Apply to every cut* and *Remove all
transitions* for a whole track or timeline. A cut has one transition, the
entry of the clip after it (decision 0058), so the end of a clip before a
cut shows the next clip's entry.

A phone has no inspector, and the touch timeline's clips are small: a cut is
a line between two thumbnails, under the selected clip's trim handles.

The desktop's edits (`transitionEdits.ts`) imported the desktop's editor
state, which the phone cannot import (CLAUDE.md, "Mobile editor").

## Options considered

1. Only the *Transition* tool, on the selected clip — no new gesture, but
   which cut it means (the one before or after the clip) is a guess, and a
   cut cannot be reached without selecting one of its clips first.
2. A mark on every cut of the main track, tapped to open that cut's
   transition — what phone editors do; the mark also shows which cuts have a
   transition.

## Decision

**Both, around one sheet.** Every cut of the main track (two clips that
touch and can take a transition: videos and pictures) has a 16-pixel mark in
the lane's middle, filled with the accent when the cut has a transition. A
tap within 16 CSS pixels of a cut opens its sheet (the end of the clip
before it, which shows the cut's transition). With a clip selected,
*Transition* in the tools opens the sheet on the cut after the clip, or on
its start when it has none. A finger on a selected clip's handle now trims
only once it leaves a tap's reach (as for cues and titles), so a tap on a
cut under a handle still opens the cut.

**The sheet shows one edge**, with *Start* and *End* to switch: what the
edge is (a cut from or to another clip, or the clip appearing over or
disappearing into what is below), the kind (none, fade, slide, zoom), its
direction for a slide or zoom, its duration (0.1 to 3 s on the slider, sent
when the finger leaves it), the note when the clip before holds its last
frame, *Apply to every cut* (`applyTransitionToCuts` with the clip's track,
one undo step, the cuts counted in a notice) and *Remove*. The preview goes
halfway through the entry the sheet shows after it opens and after each
change, so the blend is seen without playing.

**The edits are the desktop's.** `ClipTransitionEdits` now takes the editor
it sends through, as `TextAnimationEdits` did in decision 0150; the
interface both take, `ClipEditor`, moved to `state/clipEditor.ts`.

## Consequences

- The marks are drawn on the main track only; transitions of overlay tracks
  (made on the computer) are reached from their clips there.
- *Remove all transitions* stays on the computer: on the phone, a cut's
  *Remove*, or undo after *Apply to every cut*.
- A trim starts ten pixels later than before; the clip's edge then jumps to
  the finger, as a cue's does.
