// The moments to check (docs/ux.md, "Check and correct"): the stretches where a
// blur's tracker was unsure, across the edit, and the next one to look at.

import type { ClipView, ProjectView, UnsureRangeView } from "../api/types";

export interface UnsureMoment {
  clipId: number;
  effectId: number;
  startTicks: number;
  /** Excluded. */
  endTicks: number;
  /** Where to put the playhead to look at it. */
  middleTicks: number;
  confidence: UnsureRangeView["confidence"];
}

/** A stretch where one of a clip's blurs was unsure. */
export interface ClipUnsureRange {
  /**
   * Unique on the clip, for keyed lists: two blurs can be unsure from the same
   * moment (both faces lost at a cut, or both ranges cut back to the start of a
   * split clip), so the start alone does not tell their ranges apart.
   */
  key: string;
  effectId: number;
  range: UnsureRangeView;
}

/** The stretches to check on `clip`: the unsure ranges of its blurs that are on. */
export function unsureRangesOfClip(clip: ClipView): ClipUnsureRange[] {
  return clip.trackedBlurs
    .filter((blur) => blur.isEnabled)
    .flatMap((blur) =>
      blur.unsureRanges.map((range, index) => ({ key: `${blur.effectId}:${index}`, effectId: blur.effectId, range })),
    );
}

/** Every moment to check of the edit (of one clip when `clipId` is given), in time order. */
export function unsureMoments(view: ProjectView, clipId?: number): UnsureMoment[] {
  return view.tracks
    .flatMap((track) => track.clips)
    .filter((clip) => clipId === undefined || clip.id === clipId)
    .flatMap((clip) =>
      unsureRangesOfClip(clip).map(({ effectId, range }) => ({
        clipId: clip.id,
        effectId,
        startTicks: range.startTicks,
        endTicks: range.endTicks,
        middleTicks: Math.floor((range.startTicks + range.endTicks) / 2),
        confidence: range.confidence,
      })),
    )
    .sort((first, second) => first.startTicks - second.startTicks || first.clipId - second.clipId);
}

/**
 * The moment to look at after `playheadTicks`: the first one starting after
 * it, or the first of all when none is left (the search goes round). A moment
 * the playhead is already in counts as seen, so pressing again moves on.
 */
export function nextUnsureMoment(view: ProjectView, playheadTicks: number, clipId?: number): UnsureMoment | null {
  const moments = unsureMoments(view, clipId);
  return moments.find((moment) => moment.startTicks > playheadTicks) ?? moments[0] ?? null;
}
