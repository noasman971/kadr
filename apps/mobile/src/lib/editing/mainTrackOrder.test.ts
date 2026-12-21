import { describe, expect, it } from "vitest";

import type { ClipView, TrackView } from "$desktop/api/types";
import { TICKS_PER_SECOND } from "$desktop/time/ticks";

import { clipsInNewOrder, placeAtX, placeOf, reorderRequestOf, reorderRowFor } from "./mainTrackOrder";

const SECOND = TICKS_PER_SECOND;

function clip(id: number, start: number, end: number): ClipView {
  return { id, trackId: 1, kind: "video", name: `clip ${id}`, startTicks: start * SECOND, durationTicks: (end - start) * SECOND } as ClipView;
}

// Stored out of time order on purpose: the helpers sort.
const main: TrackView = {
  id: 1,
  kind: "video",
  name: "main",
  isMuted: false,
  hasSound: true,
  isHidden: false,
  subtitleStyle: null,
  clips: [clip(2, 2, 5), clip(1, 0, 2), clip(3, 5, 9)],
};

describe("reordering the main track", () => {
  it("knows each clip's place in time order", () => {
    expect(placeOf(main, 1)).toBe(0);
    expect(placeOf(main, 3)).toBe(2);
    expect(placeOf(main, 9)).toBe(-1);
  });

  it("centres a row of large blocks when they fit", () => {
    const row = reorderRowFor(3, 400, 0, 0);
    expect(row.blockSize).toBe(56);
    expect(row.left).toBeCloseTo((400 - (3 * 60 - 4)) / 2);
    expect(placeAtX(row.left + 10, row, 3)).toBe(0);
    expect(placeAtX(row.left + row.step + 10, row, 3)).toBe(1);
    expect(placeAtX(0, row, 3)).toBe(0);
    expect(placeAtX(399, row, 3)).toBe(2);
  });

  it("shrinks the blocks for many clips, and puts the pressed one under the finger when they still do not fit", () => {
    expect(reorderRowFor(10, 400, 0, 0).blockSize).toBe(33);
    const row = reorderRowFor(40, 400, 20, 200);
    expect(row.blockSize).toBe(16);
    expect(placeAtX(200, row, 40)).toBe(20);
    expect(placeAtX(200 + row.step, row, 40)).toBe(21);
  });

  it("puts the dragged clip at its new place", () => {
    expect(clipsInNewOrder(main, 3, 0).map((each) => each.id)).toEqual([3, 1, 2]);
    expect(clipsInNewOrder(main, 1, 2).map((each) => each.id)).toEqual([2, 3, 1]);
  });

  it("sends a request only when the place changes", () => {
    expect(reorderRequestOf(main, 3, 0)).toEqual({ type: "moveClipInTrackOrder", clipId: 3, newPlace: 0 });
    expect(reorderRequestOf(main, 3, 2)).toBeNull();
  });
});
