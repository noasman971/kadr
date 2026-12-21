import { describe, expect, it } from "vitest";

import type { ClipView, ProjectView, TrackView } from "$desktop/api/types";
import { TICKS_PER_SECOND, ticksPerFrame } from "$desktop/time/ticks";

import {
  audioClipOf,
  audioDeleteRequestOf,
  audioMoveRequestOf,
  audioStartAfterMove,
  audioTimesAfterTrim,
  audioTracksOf,
  audioTrimRequestOf,
  insertionAt,
  musicPlacementAt,
} from "./audioLanes";
import { laneUnderFinger, timelineLanesOf } from "./subtitleLanes";

const SECOND = TICKS_PER_SECOND;
const THIRTY_FPS = { numerator: 30, denominator: 1 };
const FRAME = ticksPerFrame(THIRTY_FPS);

/** A clip from `start` to `end` seconds, showing its file from `sourceStart` seconds of a `fileLength`-second file. */
function clip(id: number, trackId: number, start: number, end: number, sourceStart = 0, fileLength = 60): ClipView {
  return {
    id,
    trackId,
    kind: "audio",
    name: `clip ${id}`,
    startTicks: start * SECOND,
    durationTicks: (end - start) * SECOND,
    speed: 1,
    sourceStartTicks: sourceStart * SECOND,
    sourceEndTicks: (sourceStart + end - start) * SECOND,
    sourceDurationTicks: fileLength * SECOND,
  } as ClipView;
}

function track(id: number, kind: TrackView["kind"], clips: ClipView[]): TrackView {
  return { id, kind, name: kind, isMuted: false, hasSound: true, isHidden: false, subtitleStyle: null, clips };
}

function project(tracks: TrackView[]): ProjectView {
  return {
    openingIdentity: 1,
    revision: 1,
    tracks,
    settings: { frameRateNumerator: 30, frameRateDenominator: 1 },
  } as ProjectView;
}

describe("where new media goes", () => {
  const main = track(1, "video", [clip(1, 1, 0, 4), clip(2, 1, 4, 10)]);

  it("inserts a video at the main track's cut nearest the playhead", () => {
    const view = project([main]);
    expect(insertionAt(view, 1 * SECOND)).toEqual({ kind: "insertedBefore", clipId: 1 });
    expect(insertionAt(view, 3 * SECOND)).toEqual({ kind: "insertedBefore", clipId: 2 });
    expect(insertionAt(view, 9 * SECOND)).toEqual({ kind: "insertedBefore", clipId: null });
    expect(insertionAt(view, 12 * SECOND)).toEqual({ kind: "insertedBefore", clipId: null });
  });

  it("starts music at the playhead on the first free sound lane, or a new one", () => {
    const busy = track(5, "audio", [clip(10, 5, 0, 20)]);
    const free = track(6, "audio", [clip(11, 6, 0, 3)]);
    expect(musicPlacementAt(project([main, busy, free]), 4 * SECOND)).toEqual({
      kind: "at",
      trackId: 6,
      startTicks: 4 * SECOND,
    });
    expect(musicPlacementAt(project([main, busy]), 4 * SECOND)).toEqual({
      kind: "at",
      trackId: null,
      startTicks: 4 * SECOND,
    });
  });
});

describe("the sound lanes", () => {
  const music = clip(20, 7, 2, 6, 10, 30);
  const before = clip(21, 7, 0, 1);
  const after = clip(22, 7, 9, 12);
  const lane = track(7, "audio", [before, music, after]);

  it("are the audio tracks, under the main track", () => {
    const view = project([track(1, "video", []), lane]);
    expect(audioTracksOf(view)).toEqual([lane]);
    expect(audioClipOf(view, 20)).toEqual({ track: lane, clip: music });
    expect(audioClipOf(view, 99)).toBeNull();
    const lanes = timelineLanesOf(1, 200, 22, 10, 2);
    expect(lanes.audioLanes).toHaveLength(2);
    expect(laneUnderFinger(lanes.mainTop + 5, lanes)).toEqual({ kind: "main" });
    expect(laneUnderFinger(lanes.audioLanes[0]!.top + 5, lanes)).toEqual({ kind: "audio", laneIndex: 0 });
    expect(laneUnderFinger(lanes.audioLanes[1]!.top + 5, lanes)).toEqual({ kind: "audio", laneIndex: 1 });
    expect(laneUnderFinger(199, lanes)).toEqual({ kind: "audio", laneIndex: 1 });
  });

  it("move a clip on frames, stopping at its neighbours", () => {
    expect(audioStartAfterMove(lane, music, SECOND + FRAME / 3, THIRTY_FPS)).toBe(3 * SECOND);
    expect(audioStartAfterMove(lane, music, 10 * SECOND, THIRTY_FPS)).toBe(5 * SECOND);
    expect(audioStartAfterMove(lane, music, -5 * SECOND, THIRTY_FPS)).toBe(1 * SECOND);
    expect(audioMoveRequestOf(music, 3 * SECOND)).toEqual({ type: "moveClip", clipId: 20, trackId: 7, startTicks: 3 * SECOND });
    expect(audioMoveRequestOf(music, music.startTicks)).toBeNull();
  });

  it("trim a clip within its file and its neighbours", () => {
    expect(audioTimesAfterTrim(lane, music, "start", -SECOND, THIRTY_FPS)).toEqual({
      startTicks: 1 * SECOND,
      endTicks: 6 * SECOND,
    });
    expect(audioTimesAfterTrim(lane, music, "end", 10 * SECOND, THIRTY_FPS)).toEqual({
      startTicks: 2 * SECOND,
      endTicks: 9 * SECOND,
    });
    expect(audioTimesAfterTrim(lane, music, "end", -10 * SECOND, THIRTY_FPS)).toEqual({
      startTicks: 2 * SECOND,
      endTicks: 2 * SECOND + FRAME,
    });
    const nearFileStart = clip(30, 8, 5, 8, 1, 30);
    expect(audioTimesAfterTrim(track(8, "audio", [nearFileStart]), nearFileStart, "start", -4 * SECOND, THIRTY_FPS)).toEqual({
      startTicks: 4 * SECOND,
      endTicks: 8 * SECOND,
    });
    expect(audioTrimRequestOf(music, "end", { startTicks: 2 * SECOND, endTicks: 8 * SECOND })).toEqual({
      type: "trimClip",
      clipId: 20,
      edge: "end",
      timeTicks: 8 * SECOND,
    });
    expect(audioTrimRequestOf(music, "start", { startTicks: 2 * SECOND, endTicks: 6 * SECOND })).toBeNull();
    expect(audioDeleteRequestOf(20)).toEqual({ type: "removeClips", clipIds: [20], closeGaps: false });
  });
});
