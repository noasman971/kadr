import { describe, expect, it } from "vitest";

import type { ClipView } from "../api/types";
import { TICKS_PER_SECOND, ticksPerFrame } from "../time/ticks";
import { motionOf, wholeWordsMoment } from "./titleMotion";

const SECOND = TICKS_PER_SECOND;
const RATE = { numerator: 30, denominator: 1 };

describe("what plays after a choice", () => {
  const title = (animations: Partial<ClipView["textAnimations"]>): ClipView =>
    ({
      startTicks: 10 * SECOND,
      durationTicks: 4 * SECOND,
      textAnimations: { entry: null, loop: null, exit: null, ...animations },
    }) as unknown as ClipView;
  const second = { kind: "fade" as const, direction: null, durationTicks: SECOND };

  it("is the part chosen, and nothing for a title that stands still", () => {
    expect(motionOf(title({}), "whole")).toBeNull();
    expect(motionOf(title({ entry: second }), "end")).toBeNull();
    expect(motionOf(title({ entry: second }), "start")).toEqual({ fromTicks: 10 * SECOND, untilTicks: 11.5 * SECOND });
    expect(motionOf(title({ exit: second }), "end")).toEqual({ fromTicks: 12.5 * SECOND, untilTicks: 14 * SECOND });
    expect(motionOf(title({ entry: second, loop: { kind: "pulse", periodTicks: SECOND } }), "loop")).toEqual({
      fromTicks: 11 * SECOND,
      untilTicks: 13 * SECOND,
    });
  });

  it("ends where all the words show", () => {
    const moving = title({ entry: second, exit: second });
    expect(wholeWordsMoment(moving, 10 * SECOND, RATE)).toBe(11 * SECOND);
    expect(wholeWordsMoment(moving, 12 * SECOND, RATE)).toBe(12 * SECOND);
    // Both animations share a title too short for them.
    const short = title({ entry: { ...second, durationTicks: 6 * SECOND }, exit: { ...second, durationTicks: 2 * SECOND } });
    expect(wholeWordsMoment(short, 10 * SECOND, RATE)).toBe(13 * SECOND);
    const still = title({ entry: { ...second, durationTicks: 4 * SECOND } });
    expect(wholeWordsMoment(still, 10 * SECOND, RATE)).toBe(14 * SECOND - ticksPerFrame(RATE));
  });
});
