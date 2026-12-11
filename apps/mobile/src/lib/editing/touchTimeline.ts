// The touch timeline's geometry (decision record 0047): the playhead is a
// fixed line in the middle and the timeline slides under it, so a time's place
// on the screen depends on the playhead and the zoom. Pure functions, tested
// without a screen.

import type { ClipView } from "$desktop/api/types";
import { TICKS_PER_SECOND } from "$desktop/time/ticks";

import type { ClipEdge } from "./mainTrack";

/** How far from a selected clip's edge, in CSS pixels, a finger still takes its handle. */
export const HANDLE_REACH_PIXELS = 24;
/** How far a finger may move, in CSS pixels, and still be a tap. */
export const TAP_SLOP_PIXELS = 10;

/** Where the timeline is under the playhead. */
export interface TimelinePlace {
  /** The playhead's line, in CSS pixels from the timeline's left. */
  centerX: number;
  playheadTicks: number;
  pixelsPerSecond: number;
}

/** Where `ticks` is on the screen. */
export function xOfTicks(ticks: number, place: TimelinePlace): number {
  return place.centerX + ((ticks - place.playheadTicks) / TICKS_PER_SECOND) * place.pixelsPerSecond;
}

/** The time under `x`. */
export function ticksAtX(x: number, place: TimelinePlace): number {
  return place.playheadTicks + ((x - place.centerX) / place.pixelsPerSecond) * TICKS_PER_SECOND;
}

/** The time a finger's move of `movedPixels` covers (rightwards positive). */
export function ticksOfMove(movedPixels: number, pixelsPerSecond: number): number {
  return (movedPixels / pixelsPerSecond) * TICKS_PER_SECOND;
}

/**
 * The edge of `clip` whose handle is under `x`: the nearer one within reach,
 * `null` when the finger is on neither. Handles sit on each side of an edge, so
 * a short clip's two handles can both be reached: the nearer wins.
 */
export function edgeUnderFinger(x: number, clip: ClipView, place: TimelinePlace): ClipEdge | null {
  const startDistance = Math.abs(x - xOfTicks(clip.startTicks, place));
  const endDistance = Math.abs(x - xOfTicks(clip.startTicks + clip.durationTicks, place));
  const nearest: ClipEdge = startDistance <= endDistance ? "start" : "end";
  return Math.min(startDistance, endDistance) <= HANDLE_REACH_PIXELS ? nearest : null;
}

/** Whether a finger that moved from `start` to `end` (CSS pixels) tapped. */
export function isTap(startX: number, startY: number, endX: number, endY: number): boolean {
  return Math.hypot(endX - startX, endY - startY) <= TAP_SLOP_PIXELS;
}
