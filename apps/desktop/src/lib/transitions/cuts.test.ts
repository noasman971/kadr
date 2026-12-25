import { describe, expect, it } from "vitest";

import type { ClipView, ProjectView, TrackView, TransitionView } from "../api/types";
import { TICKS_PER_SECOND, ticksPerFrame } from "../time/ticks";
import { cutToChange, cutsOf, cutsOfView, stretchOfTransition } from "./cuts";

const SECOND = TICKS_PER_SECOND;
const THIRTY_FPS = { numerator: 30, denominator: 1 };
const FRAME = ticksPerFrame(THIRTY_FPS);
const FADE: TransitionView = { kind: "fade", direction: null, durationTicks: SECOND / 2 };

/** A clip from `start` to `end` (seconds); only the fields the helpers read. */
function clip(
  id: number,
  start: number,
  end: number,
  links: { previous?: number; next?: number; entry?: TransitionView; canHave?: boolean; trackId?: number } = {},
): ClipView {
  return {
    id,
    trackId: links.trackId ?? 1,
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

function track(clips: ClipView[], changes: Partial<TrackView> = {}): TrackView {
  return { id: 1, kind: "video", isHidden: false, clips, ...changes } as TrackView;
}

describe("the cuts of a track", () => {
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
});

describe("the cut a transition of the library goes to", () => {
  // Track 1 (under): cuts at 2, 4 and 6 s. Track 2 (over it): a cut at 5 s, and a clip alone.
  const under = track([
    clip(1, 0, 2, { next: 2 }),
    clip(2, 2, 4, { previous: 1, next: 3 }),
    clip(3, 4, 6, { previous: 2, next: 4 }),
    clip(4, 6, 8, { previous: 3 }),
  ]);
  const over = track(
    [
      clip(5, 4, 5, { next: 6, trackId: 2 }),
      clip(6, 5, 6, { previous: 5, trackId: 2 }),
      clip(7, 7, 8, { trackId: 2 }),
    ],
    { id: 2 },
  );
  const titles = track([clip(8, 0, 1, { canHave: false, trackId: 3 })], { id: 3 });
  // The view lists the tracks from the top one down.
  const cuts = cutsOfView({ tracks: [titles, over, under] } as unknown as ProjectView);
  const secondsOf = (selected: ClipView | null, playheadSeconds: number) => {
    const cut = cutToChange(cuts, selected, playheadSeconds * SECOND);
    return cut && cut.ticks / SECOND;
  };
  const clipOf = (list: TrackView, id: number) => list.clips.find((candidate) => candidate.id === id) ?? null;

  it("is where the selected clip starts, or ends when nothing touches its start", () => {
    expect(secondsOf(clipOf(under, 3), 0)).toBe(4);
    expect(secondsOf(clipOf(under, 1), 8)).toBe(2);
    expect(secondsOf(clipOf(over, 6), 0)).toBe(5);
  });

  it("is the nearest to the playhead without one, on the selected clip's track first", () => {
    expect(secondsOf(null, 0)).toBe(2);
    expect(secondsOf(null, 5.1)).toBe(5);
    expect(secondsOf(clipOf(over, 7), 2)).toBe(5);
    expect(secondsOf(clipOf(titles, 8), 2)).toBe(2);
  });

  it("is the bottom track's when two are as near", () => {
    expect(secondsOf(null, 4.5)).toBe(4);
  });

  it("is none without two clips side by side, or on a hidden track", () => {
    const alone = { tracks: [track([clip(1, 0, 2)])] } as unknown as ProjectView;
    const hidden = { tracks: [{ ...under, isHidden: true }] } as unknown as ProjectView;
    expect(cutToChange(cutsOfView(alone), null, 0)).toBeNull();
    expect(cutsOfView(hidden)).toEqual([]);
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
