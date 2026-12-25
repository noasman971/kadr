// Where the handles around the element chosen on the preview stand (decision
// record 0159): a square at each corner to resize it, a round one above it to turn
// it. They stay inside the picture shown, whatever sticks out of it, and far enough
// from each other that the middle of a small title is left to move it. Everything is
// in the preview's own pixels, and pure, so it is tested without a screen.

import { applyMatrix, type AffineMatrix, type Point } from "../blur/sourceMapping";
import { boundsOf } from "./alignmentGuides";
import { pictureCentre } from "./pictureGestures";

/** The side of a corner's square. */
export const CORNER_SIDE = 9;
/** The radius of the round handle. */
export const TURN_RADIUS = 5.5;
/** How far above the element the round handle stands. */
const TURN_DISTANCE = 24;
/** The handles' middles stay this far from the picture's edges, whole. */
const MARGIN = 7;
/** At least this much between two corners' squares. */
const SMALLEST_SIDE = 32;

/** The element's box and handles, in the preview's pixels. */
export interface PlaceHandles {
  /** The box's corners, clockwise from the picture's own top left one (another way round when it is mirrored). */
  outline: Point[];
  middle: Point;
  /** The corners' squares, with the pointer shown over each. */
  corners: Array<{ point: Point; cursor: string }>;
  /** The round handle, and where the line to it leaves the box. */
  turn: Point;
  turnFrom: Point;
}

/**
 * The handles of the `width` × `height` picture drawn with `matrix` (to the
 * preview's pixels), turned by `rotation` degrees, in a preview of size `area`;
 * `null` when nothing of it is there: handles alone on an edge would hold nothing
 * one can see.
 */
export function placeHandlesOf(
  matrix: AffineMatrix,
  width: number,
  height: number,
  rotation: number,
  area: { width: number; height: number },
): PlaceHandles | null {
  const bounds = boundsOf(matrix, width, height);
  if (bounds.right <= 0 || bounds.bottom <= 0 || bounds.left >= area.width || bounds.top >= area.height) {
    return null;
  }
  const outline = [
    { x: 0, y: 0 },
    { x: width, y: 0 },
    { x: width, y: height },
    { x: 0, y: height },
  ].map((corner) => applyMatrix(matrix, corner));
  const centre = pictureCentre(matrix, width, height);
  const across = axisOf(matrix[0], matrix[1], width);
  const down = axisOf(matrix[2], matrix[3], height);
  const corners = [
    { x: -1, y: -1 },
    { x: 1, y: -1 },
    { x: 1, y: 1 },
    { x: -1, y: 1 },
  ].map((side) => {
    const direction = {
      x: side.x * across.unit.x + side.y * down.unit.x,
      y: side.x * across.unit.y + side.y * down.unit.y,
    };
    const point = {
      x: centre.x + side.x * across.unit.x * across.reach + side.y * down.unit.x * down.reach,
      y: centre.y + side.x * across.unit.y * across.reach + side.y * down.unit.y * down.reach,
    };
    return { point: keptInside(point, area), cursor: resizeCursorFor(direction) };
  });

  const up = upwards(down.unit, rotation);
  const top = { x: centre.x + up.x * down.half, y: centre.y + up.y * down.half };
  const above = (from: Point, distance: number): Point => ({ x: from.x + up.x * distance, y: from.y + up.y * distance });
  const outside = above(top, TURN_DISTANCE + down.reach - down.half);
  if (isInside(outside, area)) {
    return { outline, middle: centre, corners, turn: outside, turnFrom: top };
  }
  // No room above it: inside the box, under its top edge or the preview's.
  const shownTop = keptInside(top, area);
  return { outline, middle: centre, corners, turn: keptInside(above(shownTop, -TURN_DISTANCE), area), turnFrom: shownTop };
}

/**
 * One axis of the box: its direction, half its length, and how far from the
 * middle its handles stand (further than the corners of a small box).
 */
function axisOf(x: number, y: number, length: number): { unit: Point; half: number; reach: number } {
  const scale = Math.hypot(x, y) || 1;
  const half = (scale * length) / 2;
  return { unit: { x: x / scale, y: y / scale }, half, reach: Math.max(half, SMALLEST_SIDE / 2) };
}

/** The way up of a picture turned by `rotation`, along its axis `down`: a mirrored picture's own top is at its bottom. */
function upwards(down: Point, rotation: number): Point {
  const radians = (rotation * Math.PI) / 180;
  const pointsDown = -Math.sin(radians) * down.x + Math.cos(radians) * down.y >= 0;
  return pointsDown ? { x: -down.x, y: -down.y } : down;
}

/** The two-way arrow for a corner in `direction` from the middle. */
function resizeCursorFor(direction: Point): string {
  const degrees = ((Math.atan2(direction.y, direction.x) * 180) / Math.PI + 180) % 180;
  if (degrees < 22.5 || degrees >= 157.5) {
    return "ew-resize";
  }
  if (degrees < 67.5) {
    return "nwse-resize";
  }
  return degrees < 112.5 ? "ns-resize" : "nesw-resize";
}

function isInside(point: Point, area: { width: number; height: number }): boolean {
  const kept = keptInside(point, area);
  return kept.x === point.x && kept.y === point.y;
}

function keptInside(point: Point, area: { width: number; height: number }): Point {
  return { x: keptBetween(point.x, area.width), y: keptBetween(point.y, area.height) };
}

function keptBetween(value: number, length: number): number {
  // Before the preview is measured, there is no room at all.
  return Math.min(Math.max(value, MARGIN), Math.max(MARGIN, length - MARGIN));
}
