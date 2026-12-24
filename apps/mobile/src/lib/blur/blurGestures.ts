// The blur tool's finger gestures on the preview (phase 9j, decision record
// 0140): a box drawn around a face, moved, or resized by its corners. Points
// come in the canvas's pixels (the overlay's `viewBox`); boxes are kept in the
// source video's pixels, where tracked blurs live, with the desktop's geometry
// (`$desktop/blur/sourceMapping`).

import type { ClipOverlay, SourceRegion } from "$desktop/api/types";
import {
  applyMatrix,
  handlePosition,
  invertMatrix,
  isLargeEnough,
  movedRegion,
  regionBetween,
  resizedRegion,
  type HandleName,
  type Point,
} from "$desktop/blur/sourceMapping";

/** A phone has no hover and fingers are wide: only the four corners resize. */
export const CORNER_HANDLES: HandleName[] = ["nw", "ne", "se", "sw"];

/** How far from a corner a finger still takes it, in CSS pixels (a 44 px target). */
export const CORNER_REACH_IN_CSS_PIXELS = 22;

/**
 * A corner reaches at most this share of the box's shorter side: on a phone's
 * small preview, 22 CSS pixels can be most of a box, which could then no
 * longer be moved by its middle.
 */
const CORNER_REACH_SHARE_OF_BOX = 0.3;

/** A tap's box takes this share of the shorter side of the picture shown. */
const TAP_BOX_SHARE = 0.25;

/** What a finger on the preview does, from where it went down. */
export type BoxGesture =
  | { kind: "draw"; start: Point }
  | { kind: "move"; start: Point; region: SourceRegion }
  | { kind: "resize"; handle: HandleName; region: SourceRegion };

/** The source pixel under canvas point `point`; `null` when the clip is flattened to nothing. */
export function sourcePointOf(overlay: ClipOverlay, point: Point): Point | null {
  const canvasToSource = invertMatrix(overlay.sourceToCanvas);
  return canvasToSource ? applyMatrix(canvasToSource, point) : null;
}

/** How many source pixels one canvas pixel covers (the clip's scale, rotation aside). */
export function sourcePixelsPerCanvasPixel(overlay: ClipOverlay): number {
  const [a, b, c, d] = overlay.sourceToCanvas;
  const scale = Math.sqrt(Math.abs(a * d - b * c));
  return scale > 0 ? 1 / scale : 1;
}

/**
 * The gesture a finger starting at source point `start` begins: a corner of
 * `region` within `reachInSourcePixels` (and within 30 % of the box's shorter
 * side) resizes it, a point inside moves it, anywhere else draws a new box.
 */
export function gestureStartingAt(
  start: Point,
  region: SourceRegion | null,
  reachInSourcePixels: number,
): BoxGesture {
  if (region) {
    const reach = Math.min(reachInSourcePixels, CORNER_REACH_SHARE_OF_BOX * Math.min(region.width, region.height));
    const nearest = CORNER_HANDLES.map((handle) => ({
      handle,
      distance: Math.hypot(handlePosition(region, handle).x - start.x, handlePosition(region, handle).y - start.y),
    })).sort((first, second) => first.distance - second.distance)[0];
    if (nearest && nearest.distance <= reach) {
      return { kind: "resize", handle: nearest.handle, region };
    }
    const isInside =
      start.x >= region.left &&
      start.x <= region.left + region.width &&
      start.y >= region.top &&
      start.y <= region.top + region.height;
    if (isInside) {
      return { kind: "move", start, region };
    }
  }
  return { kind: "draw", start };
}

/** The box once the finger of `gesture` is at source point `point`, inside the visible picture. */
export function regionDuringGesture(gesture: BoxGesture, point: Point, overlay: ClipOverlay): SourceRegion {
  const bounds = overlay.visibleSource;
  switch (gesture.kind) {
    case "draw":
      return regionBetween(gesture.start, point, bounds);
    case "move":
      return movedRegion(gesture.region, { x: point.x - gesture.start.x, y: point.y - gesture.start.y }, bounds);
    case "resize":
      return resizedRegion(gesture.region, gesture.handle, point, bounds);
  }
}

/**
 * The box a tap without a drag gives: a square a quarter of the visible
 * picture's shorter side (never smaller than the tracker needs), centred on
 * the tap and kept inside the picture. On a preview zoomed `zoomScale` times,
 * it is as much smaller: a face looked at closely is a small one.
 */
export function boxAroundTap(point: Point, overlay: ClipOverlay, zoomScale = 1): SourceRegion {
  const [left, top, right, bottom] = overlay.visibleSource;
  const side = Math.min(
    Math.max(Math.min(right - left, bottom - top) * (TAP_BOX_SHARE / zoomScale), overlay.minimumRegionSide),
    right - left,
    bottom - top,
  );
  const square = { left: point.x - side / 2, top: point.y - side / 2, width: side, height: side };
  return movedRegion(square, { x: 0, y: 0 }, overlay.visibleSource);
}

/** Whether `region` can be followed: inside the picture and large enough. */
export function canFollow(region: SourceRegion | null, overlay: ClipOverlay | null): region is SourceRegion {
  return region !== null && overlay !== null && isLargeEnough(region, overlay.minimumRegionSide);
}
