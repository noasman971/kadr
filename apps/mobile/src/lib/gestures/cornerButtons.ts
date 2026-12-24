// Where the four buttons around a selected title stand (decision records 0147
// and 0148): a little outside its box's corners, and far enough from each other
// that a finger on the middle of a small title moves it, instead of taking the
// handle that turns it. Pure functions, tested without a screen.

import type { Point } from "$desktop/blur/sourceMapping";

/** How far outside the box its corner buttons stand (CSS pixels). */
const DISTANCE_IN_CSS_PIXELS = 8;
/** Half a corner button: they stay whole inside the preview. */
const BUTTON_RADIUS_IN_CSS_PIXELS = 14;
/**
 * How far to the left and to the right of the middle they stand at least (CSS
 * pixels): a finger's target reaches 22 pixels around a button, which leaves
 * 44 between them.
 */
const SMALLEST_REACH_BESIDE_MIDDLE = 44;

/** Where the canvas is inside the preview: CSS pixels per canvas pixel, its corner, and the preview's size. */
export interface CanvasOnScreen {
  scale: number;
  left: number;
  top: number;
  width: number;
  height: number;
}

/** The box's corners (canvas pixels), clockwise from the top left one. */
export type BoxCorners = [Point, Point, Point, Point];

/** Where each corner's button stands, in CSS pixels from the preview's corner. */
export function cornerButtonPlaces(corners: BoxCorners, screen: CanvasOnScreen): BoxCorners {
  const [topLeft, topRight, bottomRight] = corners;
  const middle = { x: (topLeft.x + bottomRight.x) / 2, y: (topLeft.y + bottomRight.y) / 2 };
  const boxWidth = Math.hypot(topRight.x - topLeft.x, topRight.y - topLeft.y) || 1;
  /** The box's own left to right, which turns with it. */
  const along = { x: (topRight.x - topLeft.x) / boxWidth, y: (topRight.y - topLeft.y) / boxWidth };
  return corners.map((corner) => {
    const fromMiddle = { x: (corner.x - middle.x) * screen.scale, y: (corner.y - middle.y) * screen.scale };
    const length = Math.hypot(fromMiddle.x, fromMiddle.y) || 1;
    const outside = 1 + DISTANCE_IN_CSS_PIXELS / length;
    const beside = (fromMiddle.x * along.x + fromMiddle.y * along.y) * outside;
    const missing = Math.max(0, SMALLEST_REACH_BESIDE_MIDDLE - Math.abs(beside)) * (beside < 0 ? -1 : 1);
    const x = screen.left + middle.x * screen.scale + fromMiddle.x * outside + along.x * missing;
    const y = screen.top + middle.y * screen.scale + fromMiddle.y * outside + along.y * missing;
    return {
      x: clamp(x, BUTTON_RADIUS_IN_CSS_PIXELS, screen.width - BUTTON_RADIUS_IN_CSS_PIXELS),
      y: clamp(y, BUTTON_RADIUS_IN_CSS_PIXELS, screen.height - BUTTON_RADIUS_IN_CSS_PIXELS),
    };
  }) as BoxCorners;
}

function clamp(value: number, smallest: number, largest: number): number {
  // Before the preview is measured, `largest` is below `smallest`.
  return Math.min(Math.max(value, smallest), Math.max(smallest, largest));
}
