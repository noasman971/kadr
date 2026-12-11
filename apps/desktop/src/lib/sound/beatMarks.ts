// Beat markers on a timeline clip (docs/ux.md, "Sound"; decision record
// 0112): a thin line at each beat the clip plays, taller for the more marked
// beats. Edges dragged near a beat snap to it (`timeline/placement.ts`).

import type { ClipView } from "../api/types";

/** A beat drawn on a timeline clip. */
export interface BeatMark {
  /** Where the beat falls on the timeline. */
  ticks: number;
  /** Pixels from the clip's left edge. */
  left: number;
  /** How marked the beat is, from 0 to 1. */
  strength: number;
}

/** Marks closer than this to the previous one are left out: they would blur together. */
export const SMALLEST_BEAT_MARK_SPACING_IN_PIXELS = 3;

/**
 * The marks of the beats `clip` plays between `visibleStart` and `visibleEnd`
 * (pixels from its left edge), in order; a beat too close to the previous mark
 * is left out unless it is more marked, then it takes its place.
 */
export function beatMarksOf(
  clip: ClipView,
  pixelsPerTick: number,
  visibleStart: number,
  visibleEnd: number,
): BeatMark[] {
  const beats = clip.beats;
  if (!beats) {
    return [];
  }
  const marks: BeatMark[] = [];
  beats.beatTicks.forEach((ticks, index) => {
    const left = (ticks - clip.startTicks) * pixelsPerTick;
    if (left < visibleStart || left > visibleEnd) {
      return;
    }
    const mark = { ticks, left, strength: beats.strengths[index] ?? 1 };
    const previous = marks.at(-1);
    if (previous !== undefined && left - previous.left < SMALLEST_BEAT_MARK_SPACING_IN_PIXELS) {
      if (mark.strength > previous.strength) {
        marks[marks.length - 1] = mark;
      }
      return;
    }
    marks.push(mark);
  });
  return marks;
}
