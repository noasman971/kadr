// The cuts of the touch timeline's main track (phase 9o, decision record
// 0151): where two clips touch, a mark the finger taps to open the cut's
// transition. A cut has one transition, the entry of the clip after it
// (decision record 0058). Pure functions of the project view, tested without
// a back end or a screen.

import type { ClipView, ProjectView, TrackView } from "$desktop/api/types";
import { cutsOf, type Cut } from "$desktop/transitions/cuts";

/** How far from a cut (CSS pixels) a tap still opens it. */
export const CUT_REACH_IN_CSS_PIXELS = 16;

/**
 * The cuts of `track` that show their mark, drawn and tapped: at the edges of
 * the clip `selectedClipId`, its handles are there instead.
 */
export function markedCutsOf(track: TrackView, selectedClipId: number | null): Cut[] {
  return cutsOf(track).filter(({ before, after }) => before.id !== selectedClipId && after.id !== selectedClipId);
}

/**
 * The cut nearest to `x` (CSS pixels from the timeline's left) within
 * `CUT_REACH_IN_CSS_PIXELS`, given where each tick is (`xOfTicks`); `null`
 * when none is that close.
 */
export function cutUnderFinger(x: number, cuts: Cut[], xOfTicks: (ticks: number) => number): Cut | null {
  let nearest: Cut | null = null;
  let nearestDistance = CUT_REACH_IN_CSS_PIXELS;
  for (const cut of cuts) {
    const distance = Math.abs(xOfTicks(cut.ticks) - x);
    if (distance <= nearestDistance) {
      nearest = cut;
      nearestDistance = distance;
    }
  }
  return nearest;
}

/** The clip of `view` with id `clipId` on any track. */
export function clipOfView(view: ProjectView, clipId: number): ClipView | undefined {
  for (const track of view.tracks) {
    const clip = track.clips.find((candidate) => candidate.id === clipId);
    if (clip) {
      return clip;
    }
  }
  return undefined;
}

/** Whether the playhead going from `from` to `to` reaches or passes one of `cuts`: the phone ticks. */
export function passesCut(cuts: Cut[], from: number, to: number): boolean {
  return cuts.some(({ ticks }) => (from < ticks && ticks <= to) || (to <= ticks && ticks < from));
}
