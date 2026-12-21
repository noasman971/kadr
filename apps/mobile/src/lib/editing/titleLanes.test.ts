import { describe, expect, it } from "vitest";

import type { ClipView, ProjectView, TrackView } from "$desktop/api/types";
import { TICKS_PER_SECOND, ticksPerFrame } from "$desktop/time/ticks";

import {
  TITLE_LANE_HEIGHT,
  TITLE_LANE_STEP,
  addTitleRequestAt,
  momentShowingTitle,
  splitTitleRequestAt,
  titleLaneUnderFinger,
  titleLanesOf,
  titleMoveRequestOf,
  titleOf,
  titleStartAfterMove,
  titleTimesAfterTrim,
  titleTracksOf,
  titleTrimRequestOf,
  titleWordsRequestOf,
} from "./titleLanes";

const SECOND = TICKS_PER_SECOND;
const THIRTY_FPS = { numerator: 30, denominator: 1 };
const FRAME = ticksPerFrame(THIRTY_FPS);

/** A title from `start` to `end` (ticks) on track 5. Only the fields the helpers read are set. */
function title(id: number, start: number, end: number, words = "Hello", entryTicks = 0): ClipView {
  return {
    id,
    trackId: 5,
    kind: "text",
    name: words,
    startTicks: start,
    durationTicks: end - start,
    text: { text: words },
    textAnimations: { entry: entryTicks > 0 ? { kind: "fade", direction: null, durationTicks: entryTicks } : null, exit: null },
  } as ClipView;
}

function track(id: number, kind: TrackView["kind"], clips: ClipView[]): TrackView {
  return { id, kind, name: kind, isMuted: false, hasSound: false, isHidden: false, subtitleStyle: null, clips };
}

function project(tracks: TrackView[]): ProjectView {
  return { openingIdentity: 1, revision: 1, tracks } as ProjectView;
}

describe("the title lanes", () => {
  it("are the video tracks above the main one, top one first", () => {
    const titles = track(5, "video", [title(7, 0, SECOND)]);
    const moreTitles = track(6, "video", [title(8, SECOND, 2 * SECOND)]);
    const main = track(1, "video", [{ id: 2, kind: "video", startTicks: 0, durationTicks: SECOND } as ClipView]);
    const view = project([moreTitles, titles, track(3, "subtitle", []), main, track(4, "audio", [])]);
    expect(titleTracksOf(view)).toEqual([moreTitles, titles]);
    expect(titleOf(view, 7)).toEqual({ track: titles, title: titles.clips[0] });
    // The main track's clips and other kinds are not titles.
    expect(titleOf(view, 2)).toBeNull();
    expect(titleOf(view, 99)).toBeNull();
  });

  it("are laid out under the ruler, and a finger finds them with half the gap around", () => {
    const lanes = titleLanesOf(2, 22);
    expect(lanes).toEqual([
      { top: 30, height: TITLE_LANE_HEIGHT },
      { top: 30 + TITLE_LANE_STEP, height: TITLE_LANE_HEIGHT },
    ]);
    expect(titleLaneUnderFinger(29, lanes)).toBe(0);
    expect(titleLaneUnderFinger(30 + TITLE_LANE_HEIGHT + 1, lanes)).toBe(0);
    expect(titleLaneUnderFinger(30 + TITLE_LANE_STEP + 5, lanes)).toBe(1);
    expect(titleLaneUnderFinger(10, lanes)).toBeNull();
    expect(titleLaneUnderFinger(200, lanes)).toBeNull();
  });
});

describe("a new title", () => {
  it("starts on the frame the playhead shows, and needs words", () => {
    expect(addTitleRequestAt(SECOND + FRAME / 3, THIRTY_FPS, "Hi", "title")).toEqual({
      type: "addTitle",
      startTicks: SECOND,
      text: "Hi",
      style: "title",
    });
    expect(addTitleRequestAt(0, THIRTY_FPS, "  ", "title")).toBeNull();
  });

  it("changes its words only to other words", () => {
    const hello = title(7, 0, SECOND);
    expect(titleWordsRequestOf(hello, "Bye")).toEqual({ type: "setClipText", clipId: 7, changes: { text: "Bye" } });
    expect(titleWordsRequestOf(hello, "Hello")).toBeNull();
    expect(titleWordsRequestOf(hello, " ")).toBeNull();
  });
});

describe("a title's edges", () => {
  const before = title(1, 0, SECOND);
  const moved = title(2, 2 * SECOND, 3 * SECOND);
  const after = title(3, 4 * SECOND, 5 * SECOND);
  const lane = track(5, "video", [before, moved, after]);

  it("stop against the titles around it", () => {
    expect(titleTimesAfterTrim(lane, moved, "start", -3 * SECOND, THIRTY_FPS)).toEqual({
      startTicks: SECOND,
      endTicks: 3 * SECOND,
    });
    expect(titleTimesAfterTrim(lane, moved, "end", 5 * SECOND, THIRTY_FPS)).toEqual({
      startTicks: 2 * SECOND,
      endTicks: 4 * SECOND,
    });
  });

  it("keep at least one frame, on frame starts", () => {
    expect(titleTimesAfterTrim(lane, moved, "start", 3 * SECOND, THIRTY_FPS).startTicks).toBe(3 * SECOND - FRAME);
    expect(titleTimesAfterTrim(lane, moved, "end", -SECOND - FRAME / 3, THIRTY_FPS).endTicks).toBe(2 * SECOND + FRAME);
    expect(titleTimesAfterTrim(lane, moved, "end", FRAME / 4, THIRTY_FPS).endTicks).toBe(3 * SECOND);
  });

  it("are sent one edge at a time", () => {
    expect(titleTrimRequestOf(moved, { startTicks: SECOND, endTicks: 3 * SECOND })).toEqual({
      type: "trimClip",
      clipId: 2,
      edge: "start",
      timeTicks: SECOND,
    });
    expect(titleTrimRequestOf(moved, { startTicks: 2 * SECOND, endTicks: 4 * SECOND })).toEqual({
      type: "trimClip",
      clipId: 2,
      edge: "end",
      timeTicks: 4 * SECOND,
    });
    expect(titleTrimRequestOf(moved, { startTicks: 2 * SECOND, endTicks: 3 * SECOND })).toBeNull();
  });
});

describe("moving a title along its lane", () => {
  const before = title(1, 0, SECOND);
  const moved = title(2, 2 * SECOND, 3 * SECOND);
  const after = title(3, 4 * SECOND, 5 * SECOND);
  const lane = track(5, "video", [before, moved, after]);

  it("stays in the free space between the titles around it", () => {
    expect(titleStartAfterMove(lane, moved, -5 * SECOND, THIRTY_FPS)).toBe(SECOND);
    expect(titleStartAfterMove(lane, moved, 5 * SECOND, THIRTY_FPS)).toBe(3 * SECOND);
    expect(titleStartAfterMove(lane, moved, SECOND / 2 + FRAME / 3, THIRTY_FPS)).toBe(2 * SECOND + SECOND / 2);
    expect(titleStartAfterMove(track(5, "video", [moved]), moved, -9 * SECOND, THIRTY_FPS)).toBe(0);
  });

  it("is sent on its own lane", () => {
    expect(titleMoveRequestOf(moved, 3 * SECOND)).toEqual({ type: "moveClip", clipId: 2, trackId: 5, startTicks: 3 * SECOND });
    expect(titleMoveRequestOf(moved, 2 * SECOND)).toBeNull();
  });
});

describe("cutting and showing a title", () => {
  it("cuts at the playhead's frame, inside the title only", () => {
    const hello = title(7, SECOND, 3 * SECOND);
    expect(splitTitleRequestAt(hello, 2 * SECOND + 5, THIRTY_FPS)).toEqual({
      type: "splitClips",
      clipIds: [7],
      timeTicks: 2 * SECOND,
    });
    expect(splitTitleRequestAt(hello, SECOND, THIRTY_FPS)).toBeNull();
    expect(splitTitleRequestAt(hello, 3 * SECOND, THIRTY_FPS)).toBeNull();
  });

  it("brings the playhead in, after the entry animation", () => {
    const fading = title(7, SECOND, 3 * SECOND, "Hello", SECOND / 2);
    expect(momentShowingTitle(fading, 2 * SECOND, THIRTY_FPS)).toBeNull();
    expect(momentShowingTitle(fading, 0, THIRTY_FPS)).toBe(SECOND + SECOND / 2);
    expect(momentShowingTitle(title(8, SECOND, SECOND + FRAME, "Hi", SECOND), 0, THIRTY_FPS)).toBe(SECOND);
  });
});
