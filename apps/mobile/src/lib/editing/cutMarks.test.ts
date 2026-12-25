import { describe, expect, it } from "vitest";

import type { ClipView, TrackView } from "$desktop/api/types";
import { TICKS_PER_SECOND } from "$desktop/time/ticks";
import { cutsOf } from "$desktop/transitions/cuts";

import { CUT_REACH_IN_CSS_PIXELS, cutUnderFinger, markedCutsOf, passesCut } from "./cutMarks";

const SECOND = TICKS_PER_SECOND;

/** A clip from `start` to `end` (seconds); only the fields the helpers read. */
function clip(
  id: number,
  start: number,
  end: number,
  links: { previous?: number; next?: number } = {},
): ClipView {
  return {
    id,
    trackId: 1,
    kind: "video",
    startTicks: start * SECOND,
    durationTicks: (end - start) * SECOND,
    transitions: {
      canHaveTransitions: true,
      entry: null,
      exit: null,
      previousClipId: links.previous ?? null,
      nextClipId: links.next ?? null,
      heldFrameTicks: 0,
    },
  } as ClipView;
}

function track(clips: ClipView[]): TrackView {
  return { id: 1, kind: "video", clips } as TrackView;
}

describe("the cuts of the main track", () => {
  it("are tapped within reach, the nearest first", () => {
    const cuts = cutsOf(
      track([clip(1, 0, 1, { next: 2 }), clip(2, 1, 2, { previous: 1, next: 3 }), clip(3, 2, 3, { previous: 2 })]),
    );
    // 60 CSS pixels a second, the timeline's start at x = 0.
    const xOf = (ticks: number) => (ticks / SECOND) * 60;
    expect(cutUnderFinger(65, cuts, xOf)?.after.id).toBe(2);
    expect(cutUnderFinger(115, cuts, xOf)?.after.id).toBe(3);
    expect(cutUnderFinger(60 + CUT_REACH_IN_CSS_PIXELS + 1, cuts, xOf)).toBeNull();
  });
});

describe("the marks of the cuts", () => {
  const clips = track([
    clip(1, 0, 1, { next: 2 }),
    clip(2, 1, 2, { previous: 1, next: 3 }),
    clip(3, 2, 3, { previous: 2, next: 4 }),
    clip(4, 3, 4, { previous: 3 }),
  ]);
  const secondsMarked = (selectedClipId: number | null) => markedCutsOf(clips, selectedClipId).map((cut) => cut.ticks / SECOND);

  it("give way to the selected clip's handles", () => {
    expect(secondsMarked(2)).toEqual([3]);
    expect(secondsMarked(4)).toEqual([1, 2]);
  });

  it("are on every cut when no clip of the track is selected", () => {
    expect(secondsMarked(null)).toEqual([1, 2, 3]);
    expect(secondsMarked(99)).toEqual([1, 2, 3]);
  });
});

describe("the playhead under a finger", () => {
  const cuts = cutsOf(track([clip(1, 0, 3, { next: 2 }), clip(2, 3, 5, { previous: 1 })]));

  it("ticks once at a cut, reached or passed either way", () => {
    expect(passesCut(cuts, 2.9 * SECOND, 3 * SECOND)).toBe(true);
    expect(passesCut(cuts, 3 * SECOND, 3.1 * SECOND)).toBe(false);
    expect(passesCut(cuts, 3.1 * SECOND, 2.8 * SECOND)).toBe(true);
    expect(passesCut(cuts, 1 * SECOND, 2 * SECOND)).toBe(false);
  });
});
