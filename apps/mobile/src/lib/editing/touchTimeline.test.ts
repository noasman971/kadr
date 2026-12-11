import { describe, expect, it } from "vitest";

import type { ClipView } from "$desktop/api/types";
import { TICKS_PER_SECOND } from "$desktop/time/ticks";

import { HANDLE_REACH_PIXELS, edgeUnderFinger, isTap, ticksAtX, ticksOfMove, xOfTicks } from "./touchTimeline";

const SECOND = TICKS_PER_SECOND;

/** The playhead at 10 s in the middle of a 400 px wide timeline, 50 px per second. */
const place = { centerX: 200, playheadTicks: 10 * SECOND, pixelsPerSecond: 50 };

function clip(startSeconds: number, durationSeconds: number): ClipView {
  return { id: 1, startTicks: startSeconds * SECOND, durationTicks: durationSeconds * SECOND } as ClipView;
}

describe("the touch timeline", () => {
  it("puts the playhead's time on the middle line", () => {
    expect(xOfTicks(10 * SECOND, place)).toBe(200);
    expect(xOfTicks(12 * SECOND, place)).toBe(300);
    expect(ticksAtX(100, place)).toBe(8 * SECOND);
    expect(ticksOfMove(-25, 50)).toBe(-SECOND / 2);
  });

  it("finds the handle under a finger, the nearer when both are within reach", () => {
    // The clip covers 150 to 250 px.
    const twoSeconds = clip(9, 2);
    expect(edgeUnderFinger(150 - HANDLE_REACH_PIXELS, twoSeconds, place)).toBe("start");
    expect(edgeUnderFinger(260, twoSeconds, place)).toBe("end");
    expect(edgeUnderFinger(200, twoSeconds, place)).toBeNull();
    // 20 px wide: both in reach.
    const short = clip(10, 0.4);
    expect(edgeUnderFinger(203, short, place)).toBe("start");
    expect(edgeUnderFinger(215, short, place)).toBe("end");
  });

  it("tells a tap from a drag", () => {
    expect(isTap(10, 10, 16, 14)).toBe(true);
    expect(isTap(10, 10, 30, 10)).toBe(false);
  });
});
