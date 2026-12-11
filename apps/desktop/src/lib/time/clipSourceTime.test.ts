import { describe, expect, it } from "vitest";

import { fastestSpeedOf, sourceTicksAt } from "./clipSourceTime";
import { TICKS_PER_SECOND } from "./ticks";

const second = TICKS_PER_SECOND;

describe("sourceTicksAt", () => {
  it("adds the time in the clip at its speed without a map", () => {
    const clip = { sourceStartTicks: 2 * second, speed: 1.5, sourceTimeMap: null };
    expect(sourceTicksAt(clip, 2 * second)).toBe(5 * second);
  });

  it("goes backwards through a reversed clip's range", () => {
    // Source 1–5 s backwards: the start shows the last moment, the end the first.
    const clip = {
      sourceStartTicks: second,
      speed: 1,
      sourceTimeMap: [
        [0, 5 * second - 1],
        [4 * second, second - 1],
      ] as Array<[number, number]>,
    };
    expect(sourceTicksAt(clip, 0)).toBe(5 * second - 1);
    expect(sourceTicksAt(clip, second)).toBe(4 * second - 1);
    expect(sourceTicksAt(clip, 4 * second)).toBe(second - 1);
  });

  it("interpolates between a curve's moments and continues past its ends", () => {
    const clip = {
      sourceStartTicks: 0,
      speed: 1,
      sourceTimeMap: [
        [0, 0],
        [second, 2 * second],
        [2 * second, 3 * second],
      ] as Array<[number, number]>,
    };
    expect(sourceTicksAt(clip, second / 2)).toBe(second);
    expect(sourceTicksAt(clip, 1.5 * second)).toBe(2.5 * second);
    expect(sourceTicksAt(clip, 3 * second)).toBe(4 * second);
  });
});

describe("fastestSpeedOf", () => {
  it("reads the curve's fastest speed, or the one speed", () => {
    expect(fastestSpeedOf({ speed: 2, speedCurve: null })).toBe(2);
    expect(fastestSpeedOf({ speed: 1, speedCurve: { points: [], slowest: 0.2, fastest: 4 } })).toBe(4);
  });
});
