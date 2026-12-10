import { describe, expect, it } from "vitest";

import { PASS_CRITERIA, verdictsAtSize, type MeasuredAtOneSize } from "./passCriteria";
import type { Distribution } from "./statistics";

function spread(p95: number): Distribution {
  return { count: 100, p50: p95 / 2, p95, max: p95 * 2, mean: p95 / 2 };
}

/** A measurement that meets every criterion exactly at its limit. */
function justSmoothEnough(): MeasuredAtOneSize {
  return {
    plannedFrames: 100,
    onTimeFrames: 95,
    slotMilliseconds: 1_000 / 30,
    frameInterval: spread(40),
    playbackTauriCost: spread(PASS_CRITERIA.largestTauriCostP95Milliseconds),
    scrubbingLatency: spread(PASS_CRITERIA.longestScrubbingLatencyP95Milliseconds),
    scrubbingTauriCost: spread(PASS_CRITERIA.largestTauriCostP95Milliseconds),
  };
}

const SIZE = { width: 1080, height: 1474 };

describe("verdictsAtSize", () => {
  it("passes a measurement at every limit, the frame interval limit being 40 ms at 30 fps", () => {
    const verdict = verdictsAtSize("preview area", SIZE, justSmoothEnough());

    expect(verdict.passed).toBe(true);
    expect(verdict.criteria.map((criterion) => criterion.limit)).toEqual([0.95, 40, 150, 10, 10]);
  });

  it("fails on any criterion missed, and names it", () => {
    const verdict = verdictsAtSize("preview area", SIZE, { ...justSmoothEnough(), onTimeFrames: 94, playbackTauriCost: spread(10.5) });

    expect(verdict.passed).toBe(false);
    expect(verdict.criteria.filter((criterion) => criterion.passed === false).map((criterion) => criterion.criterion)).toEqual([
      "playback: share of frames shown in their slot",
      "playback: p95 cost Tauri adds (ms)",
    ]);
  });

  it("tells smooth playback and scrubbing apart from Tauri's cost", () => {
    const tooCostly = verdictsAtSize("preview area", SIZE, { ...justSmoothEnough(), playbackTauriCost: spread(18) });
    expect(tooCostly).toMatchObject({ passed: false, playbackAndScrubbingPassed: true });

    const late = verdictsAtSize("preview area", SIZE, { ...justSmoothEnough(), onTimeFrames: 80 });
    expect(late).toMatchObject({ passed: false, playbackAndScrubbingPassed: false });
  });

  it("says unknown, not passed, when something could not be measured", () => {
    const verdict = verdictsAtSize("preview area", SIZE, { ...justSmoothEnough(), scrubbingLatency: null });

    expect(verdict.passed).toBeNull();
    expect(verdict.playbackAndScrubbingPassed).toBeNull();
    expect(verdict.criteria[2]).toMatchObject({ measured: null, passed: null });
  });

  it("scales the frame interval limit with the slot at other frame rates", () => {
    const verdict = verdictsAtSize("preview area", SIZE, { ...justSmoothEnough(), slotMilliseconds: 1_000 / 60, frameInterval: spread(20) });

    expect(verdict.criteria[1]).toMatchObject({ limit: 20, passed: true });
  });
});
