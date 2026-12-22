// The durations the transition sheet's slider offers (decision record 0154):
// from a tenth of a second, in tenths, up to the longest transition the clips
// have real pictures for. A longer one is never offered.

import { TICKS_PER_SECOND } from "$desktop/time/ticks";

/** The slider's own longest duration: past it, a transition drags. */
const LONGEST_OFFERED_TICKS = 1.5 * TICKS_PER_SECOND;
const STEP_TICKS = TICKS_PER_SECOND / 10;
/** The back end refuses a transition shorter than this (`SHORTEST_TRANSITION`). */
const SHORTEST_TICKS = 0.04 * TICKS_PER_SECOND;

/**
 * The durations to choose from when the longest possible one is `longestTicks`:
 * every tenth of a second, then that longest one; nothing when none fits.
 */
export function durationStepsOf(longestTicks: number): number[] {
  if (longestTicks < SHORTEST_TICKS) {
    return [];
  }
  const longest = Math.min(longestTicks, LONGEST_OFFERED_TICKS);
  const steps: number[] = [];
  // A tenth too close to the longest one gives way to it.
  for (let index = 1; index * STEP_TICKS <= longest - STEP_TICKS / 2; index += 1) {
    steps.push(index * STEP_TICKS);
  }
  return [...steps, longest];
}

/** The place in `steps` of the one closest to `ticks`. */
export function nearestStepTo(steps: number[], ticks: number): number {
  let nearest = 0;
  steps.forEach((step, index) => {
    if (Math.abs(step - ticks) < Math.abs((steps[nearest] ?? 0) - ticks)) {
      nearest = index;
    }
  });
  return nearest;
}

/** A duration in seconds as the sheet writes it: never more than it is, to the hundredth. */
export function secondsShown(ticks: number): number {
  return Math.floor((ticks / TICKS_PER_SECOND) * 100 + 1e-6) / 100;
}
