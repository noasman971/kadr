# 0058. Transitions at every cut: one command, one transition per cut, the last frame held where the source ends

- Status: Accepted
- Date: 2026-12-03

## Context

Phase 8a stored transitions on clip edges (decision record 0050), but only one
edge could be set at a time, the desktop app had no way to set them at all, and
Claude's `add_transition` still faded clips with opacity keyframes. Phase 8i
(issue #37) makes transitions usable: set, change or remove one at a cut or at a
clip's start or end, and put the same transition at every cut of the timeline, of
a track or around chosen clips, **in one undo step**.

Two questions come with it:

1. A cut has two edges, the end of the clip before it and the start of the clip
   after it. Both can hold a transition, and the renderer would draw both. Which
   one is "the transition at this cut"?
2. At a cut, the clip before keeps showing underneath, past its end, for the
   length of the transition. Where its source file has no pictures left (a clip
   that already runs to the end of its file, or an image), what happens?

## Options considered for the missing source

1. **Refuse** the transition at that cut. "Apply to every cut" then fails, or does
   only part of what was asked and needs a list of the cuts it skipped.
2. **Shorten** the transition to the source that is left. The asked duration
   silently changes, and a cut with no handle at all gets no transition.
3. **Hold the last frame** for the rest of the transition, which the renderer
   already does (0050), and **tell the user** how long it is held. Premiere Pro
   does the same, with an "insufficient media" warning.

## Decision

- **A cut has one transition: the entry of the clip after it.** Setting a
  transition at a cut stores it there and clears the exit of the clip before. The
  app shows it at both clips (the end of the clip before shows the next clip's
  entry), and Claude's tools resolve the end of a clip at a cut to the start of
  the clip after it. A clip's own exit is only used where nothing follows it on
  its track (a fade to black, or to the tracks below).
- **Two commands in `kadr-core`, one undo step each:** `SetTransitionsAtCuts` and
  `RemoveTransitions`, on a `TransitionSelection`: the whole timeline, tracks,
  clips (both edges, and the touching edges of their neighbours), or clip starts
  (the cut before each clip, or its own start when nothing touches it). Cuts are
  listed by `cuts::find_cuts`. Only video tracks are looked at. Cuts whose later
  clip takes no transition (a text, or a sound-only clip) are skipped, with the
  rules of `validation.rs`; the command is refused only when no cut of the
  selection takes one, or when there is nothing to remove.
- **Missing source: option 3.** The command neither refuses nor shortens. Each
  `Cut` knows the source left past it, and `Cut::held_frame_duration` says how
  long the last frame is held. Claude's answers name those cuts, the app shows a
  warning in the clip inspector and counts them in the toast after "apply to
  every cut".
- **Claude's `add_transition` sets real edge transitions** (fade, slide with a
  direction, zoom in or out) on one cut or edge, `add_transitions_at_cuts` on
  every cut of the timeline, of tracks or around clips, and `remove_transitions`
  removes them. Projects that already have keyframe fades keep them: they still
  play, and `remove_transitions` tells Claude they are keyframes, removed with
  `set_keyframes`.

## Consequences

- No file format change: everything uses the edge transitions of format 2.
- A held frame shows as a short freeze at the cut. The user sees it in the app
  before exporting and can trim the clip before, or shorten the transition.
- Moving or trimming clips later can make a new cut out of a clip's start or end.
  An entry transition then plays over the new neighbour, which is what the user
  asked for at that edge; an old exit at the clip before still plays too, until a
  transition is set again at that cut.
