# 0154. Many transition styles, and pictures borrowed by a transition

- Status: Accepted
- Date: 2026-12-22

## Context

Kadr had three transitions: fade, slide and zoom (decision 0050). The owner
edits on a phone with an editor that offers dozens (flashes, blurs, wipes,
glitches…) and wants the same richness.

The owner also complained about pictures that freeze. During a transition, the
clip before the cut goes on under the clip after it, with what its file holds
past its cut (its *handle*). A clip used to the end of its file has none, and
its last picture was held for the whole transition (decision 0058). On a phone,
whole clips put end to end are the usual case, so nearly every transition froze.

The three styles were *layer motions*: a clip's opacity, position and scale
change, and no shader knows about transitions. A wipe, a glitch or a blur cannot
be said that way.

## Options considered

**Drawing the styles**

1. More layer motions (masks, blurs as layer settings) — every style adds
   settings to every layer, and styles that mix both pictures (glitch, light
   fade, whip pan) still do not fit.
2. One shader per style — about thirty pipelines to compile at start on a phone,
   and thirty places where the two renderers can differ.
3. One function `combine(style, progress, place, leaving, arriving)`, written
   once in WGSL and once in Rust, over two canvas-sized pictures.

**Real pictures instead of held ones**

1. Slow the clip down, or play its end backwards — invents a motion nobody
   filmed.
2. Refuse or shorten the transition to the handle — no transition at all between
   two whole clips.
3. Overlap the clips: the clip before ends earlier and lends its last pictures
   to the transition; the later clips close up. What phone editors do.

**Where the loan is written down**

1. On the transition (`borrowed`) — lost or wrong once the clip before is split,
   deleted or made longer, since the transition belongs to the clip after it.
2. On the clip that lends.

## Decision

**Thirty-three styles** (`kadr_core::transition_style`), each a kind and, for
some, a direction, in six categories:

| Category | Styles |
|---|---|
| Basic | fade, dip to black, dip to white |
| Movement | slide, zoom, cover, reveal, stretch, spin, shrink |
| Blur | blur dissolve, zoom blur, whip pan |
| Light | white flash, light fade, film burn |
| Shapes | wipe, diagonal wipe, circle opening, circle closing, diamond, clock wipe, blinds, split doors, slices, blink |
| Effects | pixelate, glitch, noise dissolve, vapour wipe, wave, heat haze, shake |

The names are plain descriptions of our own. One macro lists the kinds with
their name in files, display name and directions; Claude's tools, `kadr-cli` and
the back end's requests read that list, and a test compares it with the front
ends' (`apps/desktop/src/lib/transitions/transitions.ts`, which also holds the
categories, for both apps).

**Fade, slide and zoom stay layer motions**: they look as before, to the bit.

**The thirty others are combined** (`kadr-render/src/transition_combining/`,
`gpu/transitions.wgsl`):

1. The layers of the leaving clip are drawn on a transparent canvas-sized
   picture, those of the arriving clip on another, with everything they have:
   crop, colour, key, **tracked blurs**. A face is hidden before any style sees
   the picture, on both sides.
2. The styles that blur or shrink get reduced copies of each side (levels), so
   that a fixed number of points (12 on a disc, 14 along a line or an arc) gives
   a smooth blur of any size.
3. `combine` gives each canvas pixel its colour, and the result is laid over the
   tracks below, in the clip's blend mode.

A side with no clip (a transition at the free start or end of a track) is
transparent, and a side always covers what is under it, even where it has no
picture: a reveal with nothing before it uncovers the clip over the lower
tracks, instead of showing it at once.

The random parts come from an integer hash, the same on every processor. Easing
is inside the function; the clips' own keyframes go on during the transition.
`combine.rs` is the reference; `gpu_matches_cpu.rs` compares every style and
direction at several moments.

**A transition of the phone borrows what the file does not have**
(`kadr-app-backend/src/editing/cut_transitions.rs`). On the main track (the
bottom video track), when the clip before the cut has too short a handle, its
end moves earlier by the missing time and the later clips close up: its last
pictures play under the entering clip instead of alone before it. The edit gets
shorter by as much.

- The loan is written on the clip that lends (`lent_to_transition`, zero and
  left out of the file by default). A split keeps it on the part that touches the
  cut, deleting the clip deletes it, and making the end longer uses it up.
- Each change first gives back what was borrowed, then borrows what the new
  duration needs, as one net move and one undo step. Removing the transition
  gives everything back. A clip trimmed meanwhile gets back what its file still
  has: giving back never fails.
- The longest transition shows only real pictures: at most the entering clip,
  the handle plus what can be lent, and 5 s. A clip that lends keeps 0.1 s
  between its own two transitions. Photos and freeze frames can be held without
  limit: they are still pictures.
- Below 0.04 s there is no place for a transition: one cut refuses it, *every
  cut* skips it and says how many it skipped. *Every cut* shares a short clip
  between its two transitions.
- The later clips move as for a trim on the phone (`RippleTrimClip`): the main
  track and the subtitles follow, titles and music on other tracks stay.
- Other video tracks do not close up: there, a transition is as long as the
  handle, and holds a picture only when there is no handle at all.

**The computer keeps its rules** (its tracks are not magnetic): a transition
never moves a clip. Its duration field now stops at the handle for a cut between
videos, unless there is none; then the last picture is held, and the inspector
says so, as before.

**File format 14** adds the thirty styles and `lent_to_transition`. Older files
need no change; an older Kadr says that the file comes from a newer version.

**The phone's sheet** shows the styles in six tabs, as tiles that move the cut's own two
pictures. It starts at 46 % of the screen and grows to what its tab shows when pulled up,
never leaving less than a 160-pixel preview (decision record 0145).

## Consequences

- A new style is a line in the macro, a function in `combine.rs` and the same one
  in `transitions.wgsl`, a line in `transitions.ts` with its two names, and a
  format version.
- During a combined transition the canvas is drawn up to three times (each side,
  then the combination). Speeds are in
  [rendering.md](../rendering.md#combined-transitions).
- The sound of the clip before the cut still stops at the cut, so lent pictures
  play without their sound.
- Removing a phone's transition on the computer, or with Claude, leaves the clips
  where they are: the loan stays written on the clip, and the phone gives it back
  the next time that cut's transition is changed or removed there.
- Subtitles that a loan cut or removed are not restored when it is given back
  (undo does restore them), as after a trim.
- The box of a tracked blur is drawn at the clip's resting place in the preview
  during a combined transition; the blur itself follows the picture.

## Addition of 2026-12-25: the same tiles on the computer

The computer listed the thirty-three styles by name only. Its library now has a
*Transitions* tab with the phone's moving tiles ([ux.md](../ux.md), "Transitions as
moving tiles").

- **One drawing for both apps.** The tiles' drawings, clock, pictures and cuts live in
  `apps/desktop/src/lib/transitions/`, which the phone imports; a new style is drawn
  once. They stay approximations of `combine.rs`: the preview plays the real one.
- **A tab, not a dialog.** The tiles stay open beside the preview, so that styles are
  tried one after the other. Going to a cut is not asked: the tab names the one it would
  change (`cutToChange`).
- **The computer's rules stay.** A click sends the inspector's requests
  (`setEdgeTransition`, `applyTransitionToCuts`), which never move a clip; borrowing
  pictures remains the phone's.
- **The cut's pictures are thumbnails**, asked as the timeline's are. The preview thread
  is never asked for a tile, and no tile moves while the project plays.
- **The inspector's lists stay**: they also set the direction, and the edges that touch no
  other clip.
