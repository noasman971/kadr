// The cuts of a track, and where their transitions are on the timeline (decision
// records 0058 and 0154): a cut has one transition, the entry of the clip after
// it. Pure functions of the project view, without packages: the phone's transition
// sheet uses them too.

import type { ClipEdgeName, ClipView, ProjectView, TrackView, TransitionView } from "../api/types";
import { TICKS_PER_SECOND, snapToFrame, type FrameRate } from "../time/ticks";
import { neighbourAtEdge, transitionAtEdge } from "./transitions";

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
  const clips = new Map(track.clips.map((clip) => [clip.id, clip]));
  const cuts: Cut[] = [];
  for (const before of track.clips) {
    const afterId = before.transitions?.nextClipId ?? null;
    const after = afterId === null ? undefined : clips.get(afterId);
    if (after && before.transitions.canHaveTransitions && after.transitions.canHaveTransitions) {
      cuts.push({ before, after, ticks: after.startTicks, transition: after.transitions.entry });
    }
  }
  return cuts.sort((first, second) => first.ticks - second.ticks);
}

/** The cuts of every track that shows, the bottom track's first (it is under every other). */
export function cutsOfView(view: ProjectView): Cut[] {
  return view.tracks
    .filter((track) => track.kind === "video" && !track.isHidden)
    .reverse()
    .flatMap(cutsOf);
}

/**
 * Which of `cuts` the library's transitions go to (docs/ux.md, "Transitions as
 * moving tiles"): the one where the selected clip starts, or else ends;
 * otherwise the one nearest to the playhead, on that clip's track when it has
 * cuts. `null` when there is none.
 */
export function cutToChange(cuts: Cut[], selectedClip: ClipView | null, playheadTicks: number): Cut | null {
  const own =
    cuts.find((cut) => cut.after.id === selectedClip?.id) ?? cuts.find((cut) => cut.before.id === selectedClip?.id);
  if (own) {
    return own;
  }
  const onItsTrack = cuts.filter((cut) => cut.after.trackId === selectedClip?.trackId);
  let nearest: Cut | null = null;
  for (const cut of onItsTrack.length > 0 ? onItsTrack : cuts) {
    if (!nearest || Math.abs(cut.ticks - playheadTicks) < Math.abs(nearest.ticks - playheadTicks)) {
      nearest = cut;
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
