// Reordering the main track with a long press and a drag (phase 9k, decision
// record 0141): the main track turns into a row of same-sized blocks, one per
// clip in time order (a clip of a fifth of a second stays as easy to catch as
// a long one), the pressed clip follows the finger and the others make room,
// and letting go sends one `moveClipInTrackOrder`. Pure functions, tested
// without a screen.

import type { ClipView, EditRequest, TrackView } from "$desktop/api/types";

/** How long a finger stays still before a clip lifts for reordering, in milliseconds. */
export const LONG_PRESS_MILLISECONDS = 450;

/** The largest block, in CSS pixels. */
const LARGEST_BLOCK = 56;
/** The smallest block: below it, the row is wider than the screen. */
const SMALLEST_BLOCK = 16;
/** The space between two blocks. */
const BLOCK_GAP = 4;
/** The room left at each end of the row. */
const ROW_MARGIN = 16;

/** Where the row of blocks is drawn, in CSS pixels from the timeline's left. */
export interface ReorderRow {
  /** The left of the first block. */
  left: number;
  /** A block's width and height. */
  blockSize: number;
  /** From one block's left to the next one's. */
  step: number;
}

function inTimeOrder(track: TrackView): ClipView[] {
  return [...track.clips].sort((first, second) => first.startTicks - second.startTicks);
}

/** The place (from 0, in time order) `clipId` holds in `track`; -1 when it is not there. */
export function placeOf(track: TrackView, clipId: number): number {
  return inTimeOrder(track).findIndex((clip) => clip.id === clipId);
}

/**
 * The row of `count` blocks across a timeline `width` pixels wide: centred
 * when it fits; otherwise at the smallest size, placed so that the block at
 * `pressedPlace` starts under the finger's `pressedX` (the slots past the
 * screen's edges are reached in another drag).
 */
export function reorderRowFor(count: number, width: number, pressedPlace: number, pressedX: number): ReorderRow {
  const fitting = (width - 2 * ROW_MARGIN + BLOCK_GAP) / Math.max(count, 1) - BLOCK_GAP;
  const blockSize = Math.min(LARGEST_BLOCK, Math.max(SMALLEST_BLOCK, Math.floor(fitting)));
  const step = blockSize + BLOCK_GAP;
  const rowWidth = count * step - BLOCK_GAP;
  if (rowWidth <= width - 2 * ROW_MARGIN) {
    return { left: (width - rowWidth) / 2, blockSize, step };
  }
  return { left: pressedX - (pressedPlace + 0.5) * step, blockSize, step };
}

/** The slot under a finger at `x`, clamped to the row's `count` slots. */
export function placeAtX(x: number, row: ReorderRow, count: number): number {
  const slot = Math.floor((x - row.left + BLOCK_GAP / 2) / row.step);
  return Math.min(Math.max(slot, 0), Math.max(count - 1, 0));
}

/** The track's clips in time order, `clipId` taken out and put back at `place`. */
export function clipsInNewOrder(track: TrackView, clipId: number, place: number): ClipView[] {
  const ordered = inTimeOrder(track);
  const moved = ordered.find((clip) => clip.id === clipId);
  const others = ordered.filter((clip) => clip.id !== clipId);
  if (moved) {
    others.splice(Math.min(Math.max(place, 0), others.length), 0, moved);
  }
  return others;
}

/** The request that moves `clipId` to `place`; `null` when it is already there. */
export function reorderRequestOf(track: TrackView, clipId: number, place: number): EditRequest | null {
  const current = placeOf(track, clipId);
  if (current === -1 || current === place) {
    return null;
  }
  return { type: "moveClipInTrackOrder", clipId, newPlace: place };
}
