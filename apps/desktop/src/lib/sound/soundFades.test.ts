import { describe, expect, it } from "vitest";

import type { ClipView } from "../api/types";
import { soundFadeMarksOf } from "./soundFades";

function clipWithFades(durationTicks: number, fadeInTicks: number, fadeOutTicks: number, hasSound = true): ClipView {
  return { durationTicks, hasSound, soundFades: { fadeInTicks, fadeOutTicks } } as ClipView;
}

describe("soundFadeMarksOf", () => {
  it("draws each fade over its edge", () => {
    expect(soundFadeMarksOf(clipWithFades(100, 10, 30), 2)).toEqual([
      { edge: "start", left: 0, width: 20 },
      { edge: "end", left: 140, width: 60 },
    ]);
  });

  it("shortens fades longer than the clip together, in proportion", () => {
    expect(soundFadeMarksOf(clipWithFades(100, 150, 50), 1)).toEqual([
      { edge: "start", left: 0, width: 75 },
      { edge: "end", left: 75, width: 25 },
    ]);
  });

  it("draws nothing without fades or without sound", () => {
    expect(soundFadeMarksOf(clipWithFades(100, 0, 0), 1)).toEqual([]);
    expect(soundFadeMarksOf(clipWithFades(100, 10, 10, false), 1)).toEqual([]);
  });
});
