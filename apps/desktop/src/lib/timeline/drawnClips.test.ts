import { describe, expect, it } from "vitest";

import type { ClipView } from "../api/types";
import { TICKS_PER_SECOND } from "../time/ticks";
import { clipsToDraw, drawnRangeOf } from "./drawnClips";
import { ticksToPixels } from "./timelineGeometry";

/** Clips lasting `lengths`, each `gap` after the one before; numbered from 1. */
function clipsOf(lengths: number[], gap = 0): ClipView[] {
  let startTicks = 0;
  return lengths.map((durationTicks, index) => {
    const clip = { id: index + 1, startTicks, durationTicks } as ClipView;
    startTicks += durationTicks + gap;
    return clip;
  });
}

const NONE: ReadonlySet<number> = new Set();
const idsOf = (clips: ClipView[]): number[] => clips.map((clip) => clip.id);

describe("the clips drawn", () => {
  it("are those touching the range, and the ones kept, in order", () => {
    const clips = clipsOf([10, 10, 10, 10, 10, 10], 5);
    expect(idsOf(clipsToDraw(clips, 31, 59, NONE))).toEqual([3, 4]);
    expect(idsOf(clipsToDraw(clips, 31, 59, new Set([6, 1, 4])))).toEqual([1, 3, 4, 6]);
    expect(idsOf(clipsToDraw(clips, 41, 44, NONE))).toEqual([]);
    expect(idsOf(clipsToDraw(clips, 1_000, 2_000, new Set([2])))).toEqual([2]);
    expect(clipsToDraw([], 0, 100, NONE)).toEqual([]);
  });

  it("are the track's own list when all of them are", () => {
    const clips = clipsOf([10, 10]);
    expect(clipsToDraw(clips, -5, 500, NONE)).toBe(clips);
  });

  it("hold every clip on screen at every scroll, length and zoom", () => {
    // Uneven lengths, a few of them under a pixel, and one longer than the screen.
    const lengths = Array.from({ length: 400 }, (_, index) => ((index * 7_919) % 97) * 0.05 * TICKS_PER_SECOND + 1);
    lengths[200] = 90 * TICKS_PER_SECOND;
    const clips = clipsOf(lengths, 1_000);
    const width = 900;
    for (const pixelsPerSecond of [0.1, 3, 48, 1_200]) {
      const last = clips.at(-1)!;
      const contentWidth = ticksToPixels(last.startTicks + last.durationTicks, pixelsPerSecond);
      for (let scrollLeft = 0; scrollLeft < contentWidth; scrollLeft += contentWidth / 137) {
        const range = drawnRangeOf(scrollLeft, width, pixelsPerSecond);
        const drawn = new Set(idsOf(clipsToDraw(clips, range.startTicks, range.endTicks, NONE)));
        for (const clip of clips) {
          const left = ticksToPixels(clip.startTicks, pixelsPerSecond);
          const right = left + Math.max(2, ticksToPixels(clip.durationTicks, pixelsPerSecond));
          if (right >= scrollLeft && left <= scrollLeft + width) {
            expect(drawn.has(clip.id), `clip ${clip.id} at ${scrollLeft} px, ${pixelsPerSecond} px/s`).toBe(true);
          }
        }
      }
    }
  });

  it("stay the same for a scroll of a few pixels", () => {
    expect(drawnRangeOf(1_030, 900, 48)).toEqual(drawnRangeOf(1_100, 900, 48));
    expect(drawnRangeOf(1_030, 900, 48)).not.toEqual(drawnRangeOf(1_400, 900, 48));
  });
});
