import { describe, expect, it } from "vitest";

import { TICKS_PER_SECOND } from "$desktop/time/ticks";

import { durationStepsOf, nearestStepTo, secondsShown } from "./transitionDurations";

const inSeconds = (steps: number[]) => steps.map((ticks) => Math.round((ticks / TICKS_PER_SECOND) * 1000) / 1000);
const stepsUpTo = (seconds: number) => inSeconds(durationStepsOf(seconds * TICKS_PER_SECOND));

describe("the durations a transition can have", () => {
  it("go by tenths of a second up to a second and a half", () => {
    const steps = stepsUpTo(5);
    expect(steps).toHaveLength(15);
    expect(steps[0]).toBe(0.1);
    expect(steps[14]).toBe(1.5);
  });

  it("end on the longest one the clips have pictures for, never past it", () => {
    expect(stepsUpTo(0.4)).toEqual([0.1, 0.2, 0.3, 0.4]);
    expect(stepsUpTo(0.37)).toEqual([0.1, 0.2, 0.3, 0.37]);
    // 0.3 s is too close to 0.33 s to be a step of its own.
    expect(stepsUpTo(0.33)).toEqual([0.1, 0.2, 0.33]);
    for (let longest = 0.04; longest < 1.6; longest += 0.013) {
      const steps = durationStepsOf(longest * TICKS_PER_SECOND);
      expect(steps.at(-1)).toBeCloseTo(Math.min(longest, 1.5) * TICKS_PER_SECOND, 0);
      expect(steps.every((step, index) => index === 0 || step > (steps[index - 1] ?? 0))).toBe(true);
    }
  });

  it("leave one choice when barely one fits, and none when none does", () => {
    expect(stepsUpTo(0.07)).toEqual([0.07]);
    expect(stepsUpTo(0.03)).toEqual([]);
    expect(stepsUpTo(0)).toEqual([]);
  });

  it("are found from the transition's own duration, and written without rounding up", () => {
    const steps = durationStepsOf(0.37 * TICKS_PER_SECOND);
    expect(nearestStepTo(steps, 0.21 * TICKS_PER_SECOND)).toBe(1);
    expect(nearestStepTo(steps, 3 * TICKS_PER_SECOND)).toBe(3);
    expect(secondsShown(0.3 * TICKS_PER_SECOND)).toBe(0.3);
    expect(secondsShown(0.3799 * TICKS_PER_SECOND)).toBe(0.37);
  });
});
