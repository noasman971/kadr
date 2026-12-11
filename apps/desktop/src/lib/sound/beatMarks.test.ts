import { describe, expect, it } from "vitest";

import type { ClipView } from "../api/types";
import { beatMarksOf } from "./beatMarks";

const SECOND = 705_600_000;

function clipWithBeats(beatSeconds: number[], strengths: number[]): ClipView {
  return {
    startTicks: 10 * SECOND,
    durationTicks: 4 * SECOND,
    beats: { tempoBpm: 120, beatTicks: beatSeconds.map((seconds) => seconds * SECOND), strengths },
  } as ClipView;
}

describe("beat marks", () => {
  it("places the visible beats from the clip's left edge", () => {
    const clip = clipWithBeats([10, 10.5, 11, 13.5], [1, 0.4, 0.8, 0.6]);
    const marks = beatMarksOf(clip, 100 / SECOND, 0, 200);
    expect(marks.map((mark) => mark.left)).toEqual([0, 50, 100]);
    expect(marks[1]?.strength).toBe(0.4);
  });

  it("keeps the more marked of two beats too close on screen", () => {
    const clip = clipWithBeats([10, 10.01, 10.5], [0.3, 0.9, 0.5]);
    const marks = beatMarksOf(clip, 100 / SECOND, 0, 400);
    expect(marks.map((mark) => mark.strength)).toEqual([0.9, 0.5]);
  });

  it("draws nothing for a clip without beats", () => {
    expect(beatMarksOf({ startTicks: 0, beats: null } as ClipView, 1, 0, 100)).toEqual([]);
  });
});
