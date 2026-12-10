// The arithmetic behind the touch gestures: dragging the scrub bar and the
// timeline strip with a finger, pinching the strip with two.

/** A finger on the screen, in CSS pixels. */
export interface TouchPoint {
  x: number;
  y: number;
}

/** The strip's zoom bounds, in CSS pixels per second. */
export const SMALLEST_PIXELS_PER_SECOND = 8;
export const LARGEST_PIXELS_PER_SECOND = 600;

export function distanceBetween(first: TouchPoint, second: TouchPoint): number {
  return Math.hypot(second.x - first.x, second.y - first.y);
}

/**
 * The strip's zoom while two fingers pinch: it follows the change of the
 * distance between them since the pinch began, within the bounds.
 */
export function zoomAfterPinch(zoomAtStart: number, distanceAtStart: number, distanceNow: number): number {
  if (distanceAtStart <= 0) {
    return zoomAtStart;
  }
  return clamp((zoomAtStart * distanceNow) / distanceAtStart, SMALLEST_PIXELS_PER_SECOND, LARGEST_PIXELS_PER_SECOND);
}

/** The time under `x` on a scrub bar `width` wide showing `[0, durationTicks)`. */
export function ticksAtScrubPosition(x: number, width: number, durationTicks: number): number {
  if (width <= 0 || durationTicks <= 0) {
    return 0;
  }
  return Math.round(clamp(x / width, 0, 1) * Math.max(0, durationTicks - 1));
}

/**
 * The playhead after dragging the strip by `movedPixels` (to the right moves
 * back in time: the strip follows the finger under a fixed playhead).
 */
export function ticksAfterStripDrag(
  ticksAtStart: number,
  movedPixels: number,
  pixelsPerSecond: number,
  durationTicks: number,
  ticksPerSecond: number,
): number {
  const movedTicks = (movedPixels / pixelsPerSecond) * ticksPerSecond;
  return Math.round(clamp(ticksAtStart - movedTicks, 0, Math.max(0, durationTicks - 1)));
}

/**
 * Seconds between two labelled marks on the strip: the smallest of a few round
 * steps that keeps labels at least `smallestGapPixels` apart.
 */
export function rulerStepSeconds(pixelsPerSecond: number, smallestGapPixels = 64): number {
  const steps = [0.1, 0.25, 0.5, 1, 2, 5, 10, 15, 30, 60, 120, 300];
  return steps.find((step) => step * pixelsPerSecond >= smallestGapPixels) ?? steps[steps.length - 1] ?? 300;
}

function clamp(value: number, smallest: number, largest: number): number {
  return Math.min(largest, Math.max(smallest, value));
}
