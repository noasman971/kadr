import { describe, expect, it } from "vitest";

import type { ClipView, ProjectView, TrackView, TransitionView } from "$desktop/api/types";
import { TICKS_PER_SECOND, ticksPerFrame } from "$desktop/time/ticks";

import {
  CUT_REACH_IN_CSS_PIXELS,
  cutUnderFinger,
  cutsOf,
  markedCutsOf,
  momentShowingEntry,
  passesCut,
  stretchOfTransition,
} from "./cutMarks";

const SECOND = TICKS_PER_SECOND;
const THIRTY_FPS = { numerator: 30, denominator: 1 };
const FRAME = ticksPerFrame(THIRTY_FPS);
const FADE: TransitionView = { kind: "fade", direction: null, durationTicks: SECOND / 2 };

/** A clip from `start` to `end` (seconds); only the fields the helpers read. */
function clip(
  id: number,
  start: number,
  end: number,
  links: { previous?: number; next?: number; entry?: TransitionView; canHave?: boolean } = {},
): ClipView {
  return {
    id,
    trackId: 1,
    kind: "video",
    startTicks: start * SECOND,
    durationTicks: (end - start) * SECOND,
    transitions: {
      canHaveTransitions: links.canHave ?? true,
      entry: links.entry ?? null,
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
  it("are where a clip is followed by the next one, with the next one's entry", () => {
    const cuts = cutsOf(
      track([
        clip(2, 3, 5, { previous: 1, entry: FADE }),
        clip(1, 0, 3, { next: 2 }),
        clip(3, 6, 8),
      ]),
    );
    expect(cuts.map((cut) => [cut.before.id, cut.after.id, cut.ticks / SECOND, cut.transition?.kind ?? null])).toEqual([
      [1, 2, 3, "fade"],
    ]);
  });

  it("leave out clips that take no transition", () => {
    expect(cutsOf(track([clip(1, 0, 3, { next: 2 }), clip(2, 3, 5, { previous: 1, canHave: false })]))).toEqual([]);
  });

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

describe("where the preview shows a transition", () => {
  const view = (clips: ClipView[]) => ({ durationTicks: 8 * SECOND, tracks: [track(clips)] }) as unknown as ProjectView;

  it("rests halfway through a cut's transition, on a frame's start, and plays a little around it", () => {
    const before = clip(1, 0, 3, { next: 2 });
    const after = clip(2, 3, 5, { previous: 1, entry: FADE });
    const stretch = {
      middleTicks: 3 * SECOND + SECOND / 4 - ((SECOND / 4) % FRAME),
      playFromTicks: 2.5 * SECOND,
      playToTicks: 4 * SECOND,
    };
    expect(stretchOfTransition(view([before, after]), before, "end", THIRTY_FPS)).toEqual(stretch);
    expect(stretchOfTransition(view([before, after]), after, "start", THIRTY_FPS)).toEqual(stretch);
  });

  it("rests on the cut without one", () => {
    const before = clip(1, 0, 3, { next: 2 });
    const after = clip(2, 3, 5, { previous: 1 });
    expect(stretchOfTransition(view([before, after]), before, "end", THIRTY_FPS).middleTicks).toBe(3 * SECOND);
  });

  it("stays inside the edit at its start and its end", () => {
    const first = clip(1, 0, 3, { entry: FADE });
    const last = clip(3, 5, 8);
    last.transitions.exit = FADE;
    expect(stretchOfTransition(view([first]), first, "start", THIRTY_FPS).playFromTicks).toBe(0);
    const exit = stretchOfTransition(view([last]), last, "end", THIRTY_FPS);
    expect(exit.playFromTicks).toBe(7 * SECOND);
    expect(exit.playToTicks).toBe(8 * SECOND);
    expect(exit.middleTicks).toBe(7.75 * SECOND - ((SECOND / 4) % FRAME === 0 ? 0 : (7.75 * SECOND) % FRAME));
  });
});
