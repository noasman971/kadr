import { describe, expect, it } from "vitest";

import { TICKS_PER_SECOND } from "$desktop/time/ticks";

import { waveformBarsOf } from "./waveformBars";

/** Four seconds at ten peaks a second, loud during the third one only. */
const waveform = {
  peaksPerSecond: 10,
  peaks: Uint8Array.from({ length: 40 }, (_, index) => (index >= 20 && index < 30 ? 255 : 51)),
};

function clip(sourceStart: number, sourceEnd: number, fields = {}) {
  return {
    sourceStartTicks: sourceStart * TICKS_PER_SECOND,
    sourceEndTicks: sourceEnd * TICKS_PER_SECOND,
    speed: 1,
    speedCurve: null,
    sourceTimeMap: null,
    ...fields,
  };
}

describe("the bars of a sound's waveform", () => {
  it("are as tall as the loudest moment under them", () => {
    const bars = waveformBarsOf(clip(0, 4), waveform, { pixelsPerSecond: 30, fromPixel: 0, toPixel: 120 });
    expect(bars).toHaveLength(40);
    expect(bars[0]).toEqual({ left: 0, width: 2, level: 0.2 });
    expect(bars[25]?.level).toBe(1);
    expect(bars[35]?.level).toBe(0.2);
  });

  it("start where the clip starts in its file", () => {
    const bars = waveformBarsOf(clip(2, 4), waveform, { pixelsPerSecond: 30, fromPixel: 0, toPixel: 60 });
    expect(bars.map((bar) => bar.level)).toEqual([...Array(10).fill(1), ...Array(10).fill(0.2)]);
  });

  it("keep their places while the clip slides, and only the ones on the screen are made", () => {
    const layout = { pixelsPerSecond: 30, fromPixel: 31, toPixel: 40 };
    expect(waveformBarsOf(clip(0, 4), waveform, layout).map((bar) => bar.left)).toEqual([30, 33, 36, 39]);
    expect(waveformBarsOf(clip(0, 4), waveform, { ...layout, toPixel: 31 })).toEqual([]);
  });

  it("find a loud moment shorter than a bar when zoomed out", () => {
    const quiet = { peaksPerSecond: 100, peaks: new Uint8Array(400) };
    quiet.peaks[117] = 255;
    const bars = waveformBarsOf(clip(0, 4), quiet, { pixelsPerSecond: 10, fromPixel: 0, toPixel: 40 });
    expect(bars.filter((bar) => bar.level === 1)).toHaveLength(1);
  });
});
