import { describe, expect, it } from "vitest";

import type { ClipView } from "$desktop/api/types";
import { TICKS_PER_SECOND, snapToFrame, ticksPerFrame } from "$desktop/time/ticks";

import { momentComingOnto } from "./clipMoments";

const SECOND = TICKS_PER_SECOND;
const FPS_30 = { numerator: 30, denominator: 1 };
const FRAME = ticksPerFrame(FPS_30);

function clip(startTicks: number, durationTicks: number): ClipView {
  return { startTicks, durationTicks } as ClipView;
}

describe("the playhead coming onto a clip", () => {
  it("goes to its first frame, and stays when it is on it", () => {
    const second = clip(4 * SECOND, 2 * SECOND);
    expect(momentComingOnto(second, SECOND, FPS_30)).toBe(4 * SECOND);
    expect(momentComingOnto(second, 4 * SECOND, FPS_30)).toBeNull();
    expect(momentComingOnto(second, 6 * SECOND - FRAME, FPS_30)).toBeNull();
    // Its end is the next clip's start.
    expect(momentComingOnto(second, 6 * SECOND, FPS_30)).toBe(4 * SECOND);
  });

  it("goes to the next frame when the clip starts between two", () => {
    const moment = momentComingOnto(clip(4 * SECOND + FRAME / 3, 2 * SECOND), 0, FPS_30) ?? 0;
    // Where `seek` puts the playhead.
    expect(snapToFrame(moment, FPS_30)).toBe(4 * SECOND + FRAME);
  });
});
