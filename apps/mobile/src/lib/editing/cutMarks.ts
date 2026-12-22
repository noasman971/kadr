// The cuts of the touch timeline's main track (phase 9o, decision record
// 0151): where two clips touch, a mark the finger taps to open the cut's
// transition. A cut has one transition, the entry of the clip after it
// (decision record 0058). Pure functions of the project view, tested without
// a back end or a screen.

import type { ClipEdgeName, ClipView, ProjectView, TrackView, TransitionView } from "$desktop/api/types";
import { TICKS_PER_SECOND, snapToFrame, type FrameRate } from "$desktop/time/ticks";
import { neighbourAtEdge, transitionAtEdge } from "$desktop/transitions/transitions";

/** How far from a cut (CSS pixels) a tap still opens it. */
export const CUT_REACH_IN_CSS_PIXELS = 16;

/** Two clips that touch on a track, and the transition between them. */
export interface Cut {
  /** The clip ending at the cut. */
  before: ClipView;
  /** The clip starting at the cut, whose entry is the cut's transition. */
  after: ClipView;
  ticks: number;
  transition: TransitionView | null;
}

/**
 * The cuts of `track`, in time order: each clip followed by the clip starting
 * where it ends (the back end's `nextClipId`). Cuts between clips that cannot
 * take a transition (a title, a sound) are left out.
 */
export function cutsOf(track: TrackView): Cut[] {
  const cuts: Cut[] = [];
  for (const before of track.clips) {
    const afterId = before.transitions?.nextClipId ?? null;
    const after = afterId === null ? undefined : track.clips.find((clip) => clip.id === afterId);
    if (after && before.transitions.canHaveTransitions && after.transitions.canHaveTransitions) {
      cuts.push({ before, after, ticks: after.startTicks, transition: after.transitions.entry });
    }
  }
  return cuts.sort((first, second) => first.ticks - second.ticks);
}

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

/** How much of the edit plays before and after a transition just chosen. */
const TICKS_AROUND_TRANSITION = TICKS_PER_SECOND / 2;

/** Where a transition is shown on the preview, in ticks. */
export interface TransitionStretch {
  /** Its middle, on a frame's start: where the preview rests. The edge itself when it has none. */
  middleTicks: number;
  /** From a little before it to a little after. */
  playFromTicks: number;
  playToTicks: number;
}

/**
 * Where the transition at `edge` of `clip` is on the timeline: from the cut on
 * for an entry (a cut's transition is the entry of the clip after it), up to
 * the end of the clip for an exit.
 */
export function stretchOfTransition(
  view: ProjectView,
  clip: ClipView,
  edge: ClipEdgeName,
  frameRate: FrameRate,
): TransitionStretch {
  const entering = edge === "start" ? clip : neighbourAtEdge(view, clip, "end");
  const holder = entering ?? clip;
  const lasts = Math.min(transitionAtEdge(view, clip, edge)?.durationTicks ?? 0, holder.durationTicks);
  const holderEnd = holder.startTicks + holder.durationTicks;
  const start = entering ? entering.startTicks : holderEnd - lasts;
  const middle = Math.min(start + lasts / 2, holderEnd - 1);
  return {
    middleTicks: Math.max(holder.startTicks, snapToFrame(middle, frameRate)),
    playFromTicks: Math.max(0, start - TICKS_AROUND_TRANSITION),
    playToTicks: Math.min(view.durationTicks, start + lasts + TICKS_AROUND_TRANSITION),
  };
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
