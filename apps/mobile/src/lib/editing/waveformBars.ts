// The bars of a sound's waveform on the touch timeline (decision record 0147):
// thin bars a fixed distance apart, each as tall as the loudest moment under
// it. They are counted from the clip's left edge, so they slide with the clip
// instead of shimmering. A pure function, tested without a screen.

import type { Waveform } from "$desktop/api/binaryMessages";
import type { ClipView } from "$desktop/api/types";
import { sourceTicksAt } from "$desktop/time/clipSourceTime";
import { TICKS_PER_SECOND } from "$desktop/time/ticks";

/** From one bar's left edge to the next one's, in CSS pixels. */
const BAR_STEP = 3;
const BAR_WIDTH = 2;
const LOUDEST_PEAK = 255;

/** One bar. */
export interface WaveformBar {
  /** Its left edge, in CSS pixels from the clip's. */
  left: number;
  width: number;
  /** The loudest moment under it, from 0 (silence) to 1 (full scale). */
  level: number;
}

/** What decides which bars are drawn. */
export interface WaveformLayout {
  pixelsPerSecond: number;
  /** The part of the clip on the screen, in CSS pixels from its left edge. */
  fromPixel: number;
  toPixel: number;
}

/** The bars of `clip` on the screen: what it plays of the file `waveform` describes. */
export function waveformBarsOf(
  clip: Pick<ClipView, "sourceStartTicks" | "sourceEndTicks" | "speed" | "speedCurve" | "sourceTimeMap">,
  waveform: Waveform,
  { pixelsPerSecond, fromPixel, toPixel }: WaveformLayout,
): WaveformBar[] {
  if (pixelsPerSecond <= 0 || toPixel <= fromPixel) {
    return [];
  }
  const peakAt = (pixel: number) =>
    (sourceTicksAt(clip, (pixel / pixelsPerSecond) * TICKS_PER_SECOND) / TICKS_PER_SECOND) * waveform.peaksPerSecond;
  const bars: WaveformBar[] = [];
  for (let index = Math.floor(fromPixel / BAR_STEP); index * BAR_STEP < toPixel; index += 1) {
    const left = index * BAR_STEP;
    // Played backwards, the file goes the other way.
    const [first, last] = [peakAt(left), peakAt(left + BAR_STEP)].sort((one, other) => one - other) as [number, number];
    let loudest = 0;
    const end = Math.max(Math.floor(first) + 1, Math.ceil(last));
    for (let peak = Math.max(0, Math.floor(first)); peak < end; peak += 1) {
      loudest = Math.max(loudest, waveform.peaks[peak] ?? 0);
    }
    bars.push({ left, width: BAR_WIDTH, level: loudest / LOUDEST_PEAK });
  }
  return bars;
}
