import { describe, expect, it } from "vitest";

import type { ClipView, ProjectView, TrackView } from "$desktop/api/types";
import { TICKS_PER_SECOND, ticksPerFrame } from "$desktop/time/ticks";

import {
  SUBTITLE_LANE_HEIGHT,
  SUBTITLE_LANE_STEP,
  cueAt,
  cueOf,
  cueTextRequestOf,
  cueTimesAfterTrim,
  cueTimingRequestOf,
  laneUnderFinger,
  removeCueRequestOf,
  splitCueRequestAt,
  subtitleTracksOf,
  timelineLanesOf,
} from "./subtitleLanes";

const SECOND = TICKS_PER_SECOND;
const THIRTY_FPS = { numerator: 30, denominator: 1 };
const FRAME = ticksPerFrame(THIRTY_FPS);

/** A cue from `start` to `end` (ticks) with `text`. Only the fields the helpers read are set. */
function cue(id: number, start: number, end: number, text = "words"): ClipView {
  return {
    id,
    trackId: 9,
    kind: "subtitle",
    name: text,
    startTicks: start,
    durationTicks: end - start,
    cueText: text,
  } as ClipView;
}

function track(id: number, kind: TrackView["kind"], clips: ClipView[]): TrackView {
  return { id, kind, name: kind, isMuted: false, hasSound: false, isHidden: false, subtitleStyle: null, clips };
}

function project(tracks: TrackView[]): ProjectView {
  return { openingIdentity: 1, revision: 1, tracks } as ProjectView;
}

describe("the subtitle lanes", () => {
  it("are the subtitle tracks, top one first", () => {
    const top = track(3, "subtitle", [cue(7, 0, SECOND)]);
    const lower = track(2, "subtitle", [cue(8, SECOND, 2 * SECOND)]);
    const view = project([top, track(1, "video", []), lower, track(4, "audio", [])]);
    expect(subtitleTracksOf(view)).toEqual([top, lower]);
    expect(cueOf(view, 8)).toEqual({ track: lower, cue: lower.clips[0] });
    expect(cueOf(view, 1)).toBeNull();
  });

  it("finds the cue under a time, its end belonging to the next one", () => {
    const first = cue(1, 0, 2 * SECOND);
    const second = cue(2, 2 * SECOND, 3 * SECOND);
    const lane = track(9, "subtitle", [first, second]);
    expect(cueAt(lane, 2 * SECOND - 1)).toBe(first);
    expect(cueAt(lane, 2 * SECOND)).toBe(second);
    expect(cueAt(lane, 5 * SECOND)).toBeNull();
  });

  it("stack above the main track, which fills the rest", () => {
    const lanes = timelineLanesOf(2, 200, 22, 10);
    expect(lanes.subtitleLanes).toEqual([
      { top: 30, height: SUBTITLE_LANE_HEIGHT },
      { top: 30 + SUBTITLE_LANE_STEP, height: SUBTITLE_LANE_HEIGHT },
    ]);
    expect(lanes.mainTop).toBe(30 + 2 * SUBTITLE_LANE_STEP);
    expect(lanes.mainHeight).toBe(200 - lanes.mainTop - 10);
    expect(timelineLanesOf(0, 112, 22, 10)).toEqual({ subtitleLanes: [], mainTop: 30, mainHeight: 72, audioLanes: [] });
  });

  it("tell which lane a finger is on", () => {
    const lanes = timelineLanesOf(2, 200, 22, 10);
    expect(laneUnderFinger(10, lanes)).toBeNull();
    expect(laneUnderFinger(29, lanes)).toEqual({ kind: "subtitle", laneIndex: 0 });
    expect(laneUnderFinger(45, lanes)).toEqual({ kind: "subtitle", laneIndex: 0 });
    expect(laneUnderFinger(30 + SUBTITLE_LANE_STEP + 5, lanes)).toEqual({ kind: "subtitle", laneIndex: 1 });
    expect(laneUnderFinger(lanes.mainTop + 20, lanes)).toEqual({ kind: "main" });
    expect(laneUnderFinger(60, timelineLanesOf(0, 112, 22, 10))).toEqual({ kind: "main" });
  });
});

describe("moving a cue's edge", () => {
  const before = cue(1, 0, 2 * SECOND);
  // Transcribed cues are rarely on frame starts.
  const moved = cue(2, 3 * SECOND + 1000, 5 * SECOND + 1000);
  const after = cue(3, 6 * SECOND, 7 * SECOND);
  const lane = track(9, "subtitle", [before, moved, after]);
  const projectEnd = 8 * SECOND;

  it("snaps the moved edge to a frame start and keeps the other one", () => {
    expect(cueTimesAfterTrim(lane, moved, "start", -0.5 * SECOND, THIRTY_FPS, projectEnd)).toEqual({
      startTicks: 2.5 * SECOND,
      endTicks: 5 * SECOND + 1000,
    });
    expect(cueTimesAfterTrim(lane, moved, "end", 0.5 * SECOND, THIRTY_FPS, projectEnd)).toEqual({
      startTicks: 3 * SECOND + 1000,
      endTicks: 5.5 * SECOND,
    });
  });

  it("leaves an edge barely moved where it is", () => {
    expect(cueTimesAfterTrim(lane, moved, "start", FRAME / 3, THIRTY_FPS, projectEnd)).toEqual({
      startTicks: moved.startTicks,
      endTicks: moved.startTicks + moved.durationTicks,
    });
  });

  it("stops at the cues around it", () => {
    expect(cueTimesAfterTrim(lane, moved, "start", -3 * SECOND, THIRTY_FPS, projectEnd).startTicks).toBe(2 * SECOND);
    expect(cueTimesAfterTrim(lane, moved, "end", 3 * SECOND, THIRTY_FPS, projectEnd).endTicks).toBe(6 * SECOND);
  });

  it("stops at the timeline's start and at the project's end", () => {
    const alone = track(9, "subtitle", [moved]);
    expect(cueTimesAfterTrim(alone, moved, "start", -10 * SECOND, THIRTY_FPS, projectEnd).startTicks).toBe(0);
    expect(cueTimesAfterTrim(alone, moved, "end", 10 * SECOND, THIRTY_FPS, projectEnd).endTicks).toBe(projectEnd);
  });

  it("keeps the cue at least one frame long", () => {
    expect(cueTimesAfterTrim(lane, moved, "start", 4 * SECOND, THIRTY_FPS, projectEnd).startTicks).toBe(
      5 * SECOND + 1000 - FRAME,
    );
    expect(cueTimesAfterTrim(lane, moved, "end", -4 * SECOND, THIRTY_FPS, projectEnd).endTicks).toBe(
      3 * SECOND + 1000 + FRAME,
    );
  });

  it("asks for the edge that moved only", () => {
    expect(cueTimingRequestOf(moved, { startTicks: 2.5 * SECOND, endTicks: 5 * SECOND + 1000 })).toEqual({
      type: "setSubtitleCue",
      clipId: 2,
      changes: { startTicks: 2.5 * SECOND },
    });
    expect(cueTimingRequestOf(moved, { startTicks: 3 * SECOND + 1000, endTicks: 5.5 * SECOND })).toEqual({
      type: "setSubtitleCue",
      clipId: 2,
      changes: { endTicks: 5.5 * SECOND },
    });
    expect(cueTimingRequestOf(moved, { startTicks: 3 * SECOND + 1000, endTicks: 5 * SECOND + 1000 })).toBeNull();
  });
});

describe("a cue's other changes", () => {
  const spoken = cue(4, SECOND, 3 * SECOND, "ask not what");

  it("change its words, unless they are the same or empty", () => {
    expect(cueTextRequestOf(spoken, "Ask not what")).toEqual({
      type: "setSubtitleCue",
      clipId: 4,
      changes: { text: "Ask not what" },
    });
    expect(cueTextRequestOf(spoken, "ask not what")).toBeNull();
    expect(cueTextRequestOf(spoken, "  \n")).toBeNull();
  });

  it("delete it without moving the later cues", () => {
    expect(removeCueRequestOf(4)).toEqual({ type: "removeClips", clipIds: [4] });
  });

  it("cut it at the playhead's frame, only inside it", () => {
    expect(splitCueRequestAt(spoken, 2 * SECOND + FRAME / 2, THIRTY_FPS)).toEqual({
      type: "splitClips",
      clipIds: [4],
      timeTicks: 2 * SECOND,
    });
    expect(splitCueRequestAt(spoken, SECOND, THIRTY_FPS)).toBeNull();
    expect(splitCueRequestAt(spoken, 3 * SECOND, THIRTY_FPS)).toBeNull();
  });
});
