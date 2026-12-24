// Which clips of a long timeline are drawn (decision record 0076): those on
// screen and a little around it, and those in the user's hands wherever they
// are. A timeline of thousands of clips then costs what is seen of it.

import type { ClipView } from "../api/types";
import { pixelsToTicks } from "./timelineGeometry";

/**
 * Clips are drawn this far past both sides of the screen, and the part drawn
 * moves by steps of this length: a scroll of a few pixels changes nothing.
 */
const STEP_IN_PIXELS = 256;

/** A part of the timeline, in ticks. */
export interface DrawnRange {
  startTicks: number;
  endTicks: number;
}

/** The part to draw when `widthInPixels` are seen from `scrollLeft`: one to two steps more on each side. */
export function drawnRangeOf(scrollLeft: number, widthInPixels: number, pixelsPerSecond: number): DrawnRange {
  const startStep = Math.floor(scrollLeft / STEP_IN_PIXELS) - 1;
  const endStep = Math.ceil((scrollLeft + widthInPixels) / STEP_IN_PIXELS) + 1;
  return {
    startTicks: pixelsToTicks(startStep * STEP_IN_PIXELS, pixelsPerSecond),
    endTicks: pixelsToTicks(endStep * STEP_IN_PIXELS, pixelsPerSecond),
  };
}

/** The first index of `clips` where `isPast` holds; it holds for every clip after that one. */
function firstIndexWhere(clips: ClipView[], isPast: (clip: ClipView) => boolean): number {
  let low = 0;
  let high = clips.length;
  while (low < high) {
    const middle = (low + high) >> 1;
    if (isPast(clips[middle]!)) {
      high = middle;
    } else {
      low = middle + 1;
    }
  }
  return low;
}

/**
 * The clips of a track to draw, in order: those touching the range, and those
 * of `keptClipIds` (dragged, selected, focused) wherever they are. A gesture on
 * a clip that scrolls out of the screen goes on with its element.
 *
 * The clips of a track are sorted and never overlap: both their starts and
 * their ends go up.
 */
export function clipsToDraw(
  clips: ClipView[],
  startTicks: number,
  endTicks: number,
  keptClipIds: ReadonlySet<number>,
): ClipView[] {
  const first = firstIndexWhere(clips, (clip) => clip.startTicks + clip.durationTicks >= startTicks);
  const end = firstIndexWhere(clips, (clip) => clip.startTicks > endTicks);
  if (first === 0 && end === clips.length) {
    return clips;
  }
  const isKept = (clip: ClipView): boolean => keptClipIds.has(clip.id);
  return keptClipIds.size === 0
    ? clips.slice(first, end)
    : [...clips.slice(0, first).filter(isKept), ...clips.slice(first, end), ...clips.slice(end).filter(isKept)];
}
