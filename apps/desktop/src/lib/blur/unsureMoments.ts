// The moments to check (docs/ux.md, "Check and correct"): the stretches where a
// blur's tracker was unsure, across the edit, and the next one to look at.

import type { BlurOfClip, ClipView, ProjectView, UnsureRangeView } from "../api/types";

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

/**
 * Whether `timeTicks` is in one of `clip`'s stretches to check. They may lie
 * in its handles, past its cuts, where the transition of the clip touching it
 * shows it underneath: its blurs are checked and corrected there too, the
 * clip selected and the playhead over its neighbour.
 */
export function isInUnsureRangeOf(clip: ClipView, timeTicks: number): boolean {
  return unsureRangesOfClip(clip).some(({ range }) => range.startTicks <= timeTicks && timeTicks < range.endTicks);
}

/**
 * The tooltip of a stretch to check: frames the blur never analysed (a
 * transition or a longer clip shows them since), the tracker's own doubt, or
 * both, for a stretch of the tracker's listed with those frames beside it.
 */
export function unsureRangeDescriptionKey(
  range: UnsureRangeView,
): "blur.rangeNeverAnalysed" | "blur.rangePartlyNeverAnalysed" | "blur.rangeLost" | "blur.rangeUncertain" {
  if (range.framesNeverAnalysed === "all") {
    return "blur.rangeNeverAnalysed";
  }
  if (range.framesNeverAnalysed === "part") {
    return "blur.rangePartlyNeverAnalysed";
  }
  return range.confidence === "lost" ? "blur.rangeLost" : "blur.rangeUncertain";
}

/** A blur as a notice names it: its clip's name and its number on the clip. */
export interface BlurName {
  clipName: string;
  /** From 1, as the *Blur* section numbers the clip's blurs. */
  blurNumber: number;
}

/** How to name `blurs` in `view`; a blur no longer there is left out. */
export function namesOfBlurs(view: ProjectView, blurs: BlurOfClip[]): BlurName[] {
  const clips = view.tracks.flatMap((track) => track.clips);
  return blurs.flatMap(({ clipId, effectId }) => {
    const clip = clips.find((candidate) => candidate.id === clipId);
    const index = clip ? clip.trackedBlurs.findIndex((blur) => blur.effectId === effectId) : -1;
    return clip && index >= 0 ? [{ clipName: clip.name, blurNumber: index + 1 }] : [];
  });
}

/**
 * Where `range` is drawn on `clip`'s box on the timeline, in ticks: the part
 * inside the clip, or, for a stretch wholly in its handles, the clip's nearest
 * edge (an empty range there, drawn as a sliver).
 */
export function rangeOnClipBox(clip: ClipView, range: UnsureRangeView): { startTicks: number; endTicks: number } {
  const clipEnd = clip.startTicks + clip.durationTicks;
  const startTicks = Math.min(Math.max(range.startTicks, clip.startTicks), clipEnd);
  const endTicks = Math.max(Math.min(range.endTicks, clipEnd), startTicks);
  return { startTicks, endTicks };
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
