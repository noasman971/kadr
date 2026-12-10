import { describe, expect, it } from "vitest";

import {
  LARGEST_PIXELS_PER_SECOND,
  SMALLEST_PIXELS_PER_SECOND,
  distanceBetween,
  rulerStepSeconds,
  ticksAfterStripDrag,
  ticksAtScrubPosition,
  zoomAfterPinch,
} from "./timelineGestures";

const TICKS_PER_SECOND = 705_600_000;

describe("zoomAfterPinch", () => {
  it("follows the fingers' spread", () => {
    expect(zoomAfterPinch(100, 50, 100)).toBe(200);
    expect(zoomAfterPinch(100, 100, 50)).toBe(50);
  });

  it("stays within its bounds", () => {
    expect(zoomAfterPinch(100, 10, 1_000)).toBe(LARGEST_PIXELS_PER_SECOND);
    expect(zoomAfterPinch(100, 1_000, 1)).toBe(SMALLEST_PIXELS_PER_SECOND);
    expect(zoomAfterPinch(100, 0, 50)).toBe(100);
  });
});

describe("distanceBetween", () => {
  it("is the straight-line distance", () => {
    expect(distanceBetween({ x: 0, y: 0 }, { x: 3, y: 4 })).toBe(5);
  });
});

describe("ticksAtScrubPosition", () => {
  it("maps the bar to the clip and stays inside it", () => {
    const duration = 20 * TICKS_PER_SECOND;
    expect(ticksAtScrubPosition(0, 400, duration)).toBe(0);
    expect(ticksAtScrubPosition(200, 400, duration)).toBe(Math.round((duration - 1) / 2));
    expect(ticksAtScrubPosition(500, 400, duration)).toBe(duration - 1);
    expect(ticksAtScrubPosition(-20, 400, duration)).toBe(0);
  });
});

describe("ticksAfterStripDrag", () => {
  it("moves back in time when the strip is dragged to the right", () => {
    const duration = 20 * TICKS_PER_SECOND;
    const start = 10 * TICKS_PER_SECOND;
    expect(ticksAfterStripDrag(start, 100, 100, duration, TICKS_PER_SECOND)).toBe(9 * TICKS_PER_SECOND);
    expect(ticksAfterStripDrag(start, -100, 100, duration, TICKS_PER_SECOND)).toBe(11 * TICKS_PER_SECOND);
    expect(ticksAfterStripDrag(start, 5_000, 100, duration, TICKS_PER_SECOND)).toBe(0);
  });
});

describe("rulerStepSeconds", () => {
  it("keeps labels apart at every zoom", () => {
    expect(rulerStepSeconds(600)).toBe(0.25);
    expect(rulerStepSeconds(100)).toBe(1);
    expect(rulerStepSeconds(8)).toBe(10);
  });
});
