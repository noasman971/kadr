import { describe, expect, it } from "vitest";

import type { EditRequest } from "$desktop/api/types";

import { shownTrialOf } from "./editTrials";

const size = (fontSize: number, clipId = 5): EditRequest => ({ type: "setClipText", clipId, changes: { fontSize } });
const words = (text: string): EditRequest => ({ type: "setClipText", clipId: 5, changes: { text } });
const move = (changes: Extract<EditRequest, { type: "setClipValues" }>["changes"], timeTicks = 0): EditRequest => ({
  type: "setClipValues",
  clipId: 5,
  changes,
  timeTicks,
});

describe("the edit a frame shows", () => {
  it("is none, or the only one", () => {
    expect(shownTrialOf([])).toBeNull();
    expect(shownTrialOf([size(120)])).toEqual(size(120));
  });

  it("is the last one of a setting changed again", () => {
    expect(shownTrialOf([size(120), size(80), size(100)])).toEqual(size(100));
  });

  it("has every setting of the same kind changed on the same clip", () => {
    expect(shownTrialOf([words("Hello"), size(80)])).toEqual({
      type: "setClipText",
      clipId: 5,
      changes: { text: "Hello", fontSize: 80 },
    });
    const both = [{ value: "positionX", amount: 10 } as const, { value: "positionY", amount: 20 } as const];
    expect(shownTrialOf([move(both), move([{ value: "positionX", amount: 30 }], 7)])).toEqual(
      move([{ value: "positionY", amount: 20 }, { value: "positionX", amount: 30 }], 7),
    );
  });

  it("stays the first one when the next change another thing or another clip", () => {
    expect(shownTrialOf([words("Hello"), move([{ value: "scale", amount: 2 }])])).toEqual(words("Hello"));
    expect(shownTrialOf([size(120), size(80, 6)])).toEqual(size(120));
    const strength = (effectId: number, amount: number): EditRequest => ({
      type: "setBlurSettings",
      clipId: 5,
      effectId,
      changes: { strength: amount },
    });
    expect(shownTrialOf([strength(1, 10), strength(2, 20)])).toEqual(strength(1, 10));
  });
});
