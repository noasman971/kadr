// Which moment of its file a clip shows, for the timeline's thumbnails and
// waveforms. A clip played forwards at one speed shows its start plus the time
// in the clip times its speed; one played backwards or along a speed curve
// comes with moments from the back end (`ClipView.sourceTimeMap`), the exact
// integral of its curve, and is interpolated between them (decision 0115).

import type { ClipView } from "../api/types";

/** What `sourceTicksAt` reads of a clip. */
export type ClipTiming = Pick<ClipView, "sourceStartTicks" | "speed" | "sourceTimeMap">;

/** The moment of the file (ticks) the clip shows `timeInClipTicks` after its start. */
export function sourceTicksAt(clip: ClipTiming, timeInClipTicks: number): number {
  const map = clip.sourceTimeMap;
  if (!map || map.length < 2) {
    return (clip.sourceStartTicks ?? 0) + timeInClipTicks * clip.speed;
  }
  // The pair of moments around the time (the first or last pair past the ends).
  let low = 0;
  let high = map.length - 1;
  while (high - low > 1) {
    const middle = (low + high) >> 1;
    if ((map[middle]?.[0] ?? 0) <= timeInClipTicks) {
      low = middle;
    } else {
      high = middle;
    }
  }
  const [startTime, startSource] = map[low] ?? [0, 0];
  const [endTime, endSource] = map[high] ?? [0, 0];
  const span = endTime - startTime;
  if (span <= 0) {
    return startSource;
  }
  return startSource + ((timeInClipTicks - startTime) * (endSource - startSource)) / span;
}

/** The fastest speed the clip plays at: thumbnails are spaced for it. */
export function fastestSpeedOf(clip: Pick<ClipView, "speed" | "speedCurve">): number {
  return clip.speedCurve?.fastest ?? clip.speed;
}
