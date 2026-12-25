import { describe, expect, it } from "vitest";

import type { ClipView, TrackView } from "../api/types";
import {
  SnapPointsOfGesture,
  collectSnapPoints,
  cutTimes,
  findOverlappingClip,
  snapEdges,
  trackAcceptsClip,
  trimLimits,
} from "./placement";

const SECOND = 705_600_000;
const FRAME = SECOND / 30;

function clip(id: number, startSeconds: number, durationSeconds: number, overrides: Partial<ClipView> = {}): ClipView {
  const property = { value: 1, keyframes: [] };
  return {
    id,
    trackId: 1,
    kind: "video",
    name: `clip ${id}`,
    startTicks: startSeconds * SECOND,
    durationTicks: durationSeconds * SECOND,
    mediaId: 1,
    sourceStartTicks: 0,
    sourceEndTicks: durationSeconds * SECOND,
    sourceDurationTicks: 60 * SECOND,
    speed: 1,
    direction: "forward",
    speedCurve: null,
    sourceTimeMap: null,
    keepsPitch: true,
    hasPicture: true,
    hasSound: true,
    volume: property,
    soundFades: { fadeInTicks: 0, fadeOutTicks: 0 },
    soundEffects: [],
    beats: null,
    opacity: property,
    positionX: { value: 0, keyframes: [] },
    positionY: { value: 0, keyframes: [] },
    scale: property,
    rotation: { value: 0, keyframes: [] },
    crop: { left: 0, top: 0, right: 0, bottom: 0 },
    isFlippedHorizontally: false,
    isFlippedVertically: false,
    text: null,
    cueText: null,
    colorAdjustment: null,
    colorLut: null,
    blendMode: "normal",
    backgroundFill: null,
    chromaKey: null,
    sharpen: null,
    vignette: null,
    trackedBlurs: [],
    stabilization: null,
    textAnimations: null,
    effectCount: 0,
    transitions: {
      canHaveTransitions: false,
      entry: null,
      exit: null,
      previousClipId: null,
      nextClipId: null,
      heldFrameTicks: 0,
      handleTicks: null,
      borrowedTicks: 0,
      longestTransitionTicks: { start: 0, end: 0 },
    },
    ...overrides,
  };
}

function track(clips: ClipView[], kind: TrackView["kind"] = "video"): TrackView {
  return { id: 1, kind, name: "Video 1", isMuted: false, hasSound: false, isHidden: false, subtitleStyle: null, clips };
}

describe("snapping", () => {
  const points = collectSnapPoints([track([clip(1, 0, 4), clip(2, 6, 2)])], 5 * SECOND, new Set([2]));

  it("collects clip edges, the playhead and the start, except ignored clips", () => {
    expect(points.map((point) => point.ticks / SECOND).sort((a, b) => a - b)).toEqual([0, 0, 4, 5]);
  });

  it("picks the closest point for any moving edge", () => {
    // A 2-second clip dragged to 3.9 s: its start is 0.1 s from 4 s.
    const result = snapEdges([3.9 * SECOND, 5.9 * SECOND], points, 0.2 * SECOND);
    expect(result.snappedTo).toBe(4 * SECOND);
    expect(result.shiftTicks).toBeCloseTo(0.1 * SECOND);
  });

  it("leaves edges alone when nothing is close", () => {
    expect(snapEdges([2 * SECOND], points, 0.2 * SECOND)).toEqual({ shiftTicks: 0, snappedTo: null });
  });

  it("collects the beats of other clips, not those of the clips moving", () => {
    const beats = { tempoBpm: 120, beatTicks: [0.5 * SECOND, 1 * SECOND], strengths: [1, 0.5] };
    const music = clip(3, 0, 2, { kind: "audio", beats });
    const withBeats = collectSnapPoints([track([clip(1, 2, 4)]), track([music], "audio")], 0, new Set([1]));
    expect(withBeats.map((point) => point.ticks / SECOND).sort((a, b) => a - b)).toEqual([0, 0, 0, 0.5, 1, 2]);
    const movingMusic = collectSnapPoints([track([music], "audio")], 0, new Set([3]));
    expect(movingMusic.map((point) => point.ticks)).toEqual([0, 0]);
  });

  it("collects the points of a gesture once, but for the playhead", () => {
    const tracks = [track([clip(1, 0, 4), clip(2, 6, 2)])];
    const gesturePoints = new SnapPointsOfGesture();
    const first = gesturePoints.of(tracks, 5 * SECOND, 2);
    expect(first).toEqual(points);
    // A trim moves the playhead at every move of the pointer.
    const second = gesturePoints.of(tracks, 3 * SECOND, 2);
    expect(second).toBe(first);
    expect(second).toEqual(collectSnapPoints(tracks, 3 * SECOND, new Set([2])));

    // Another gesture, and tracks changed meanwhile (by Claude).
    expect(gesturePoints.of(tracks, 0, null)).toEqual(collectSnapPoints(tracks, 0, new Set()));
    const changedTracks = [track([clip(1, 1, 4)])];
    expect(gesturePoints.of(changedTracks, 0, null)).toEqual(collectSnapPoints(changedTracks, 0, new Set()));
    gesturePoints.forget();
    expect(gesturePoints.of(changedTracks, 9, 1)).toEqual(collectSnapPoints(changedTracks, 9, new Set([1])));
  });
});

describe("overlaps", () => {
  const lane = track([clip(1, 0, 4), clip(2, 6, 2)]);

  it("finds the clip in the way", () => {
    expect(findOverlappingClip(lane, 3 * SECOND, 2 * SECOND)?.id).toBe(1);
    expect(findOverlappingClip(lane, 4 * SECOND, 2 * SECOND)).toBeNull();
  });

  it("ignores the dragged clip itself", () => {
    expect(findOverlappingClip(lane, 1 * SECOND, 2 * SECOND, new Set([1]))).toBeNull();
  });

  it("keeps sounds on audio tracks and pictures on video tracks", () => {
    expect(trackAcceptsClip(track([], "audio"), "audio")).toBe(true);
    expect(trackAcceptsClip(track([], "audio"), "text")).toBe(false);
    expect(trackAcceptsClip(track([], "video"), "image")).toBe(true);
  });

  it("keeps a video's extracted sound on audio tracks", () => {
    // The view gives a video on an audio track the kind "audio".
    const extracted = clip(1, 0, 2, { kind: "audio", hasPicture: false, hasSound: true });
    expect(trackAcceptsClip(track([], "audio"), extracted.kind)).toBe(true);
    expect(trackAcceptsClip(track([], "video"), extracted.kind)).toBe(false);
  });

  it("keeps subtitle cues on subtitle tracks, and nothing else there", () => {
    expect(trackAcceptsClip(track([], "subtitle"), "subtitle")).toBe(true);
    expect(trackAcceptsClip(track([], "video"), "subtitle")).toBe(false);
    expect(trackAcceptsClip(track([], "subtitle"), "text")).toBe(false);
    expect(trackAcceptsClip(track([], "subtitle"), "video")).toBe(false);
  });
});

describe("trimming", () => {
  it("stops at the file's start and end, at the speed of the clip", () => {
    const trimmed = clip(1, 10, 4, { sourceStartTicks: 2 * SECOND, sourceEndTicks: 10 * SECOND, speed: 2 });
    const lane = track([trimmed]);
    expect(trimLimits(trimmed, "start", lane, FRAME).earliestTicks).toBe(9 * SECOND);
    // 50 s of file left after the end, played at 2×: 25 s of timeline.
    expect(trimLimits(trimmed, "end", lane, FRAME).latestTicks).toBe(39 * SECOND);
  });

  it("takes the file after the range at the start of a clip played backwards", () => {
    const reversed = clip(1, 10, 4, {
      sourceStartTicks: 2 * SECOND,
      sourceEndTicks: 10 * SECOND,
      speed: 2,
      direction: "reversed",
    });
    const lane = track([reversed]);
    // 50 s of file after the range, played at 2×: 25 s before the clip, cut at 0.
    expect(trimLimits(reversed, "start", lane, FRAME).earliestTicks).toBe(0);
    // 2 s of file before the range: 1 s after the clip.
    expect(trimLimits(reversed, "end", lane, FRAME).latestTicks).toBe(15 * SECOND);
  });

  it("continues a speed curve at its first and last speeds", () => {
    const point = (position: number, speed: number) => ({ timeInClipTicks: 0, position, speed, curve: "linear" as const });
    const curved = clip(1, 10, 4, {
      sourceStartTicks: 2 * SECOND,
      sourceEndTicks: 10 * SECOND,
      speedCurve: { points: [point(0, 4), point(1, 0.5)], slowest: 0.5, fastest: 4 },
    });
    const lane = track([curved]);
    expect(trimLimits(curved, "start", lane, FRAME).earliestTicks).toBe(9.5 * SECOND);
    // 50 s of file after the range at the last speed, 0.5×: 100 s after the clip.
    expect(trimLimits(curved, "end", lane, FRAME).latestTicks).toBe(114 * SECOND);
  });

  it("stops at the neighbours and keeps one frame", () => {
    const middle = clip(2, 5, 2, { sourceStartTicks: 30 * SECOND, sourceEndTicks: 32 * SECOND });
    const lane = track([clip(1, 0, 4), middle, clip(3, 8, 1)]);
    expect(trimLimits(middle, "start", lane, FRAME)).toEqual({ earliestTicks: 4 * SECOND, latestTicks: 7 * SECOND - FRAME });
    expect(trimLimits(middle, "end", lane, FRAME)).toEqual({ earliestTicks: 5 * SECOND + FRAME, latestTicks: 8 * SECOND });
  });

  it("lets cues grow up to their neighbours, with no file to run out of", () => {
    const cue = clip(2, 3, 1, { kind: "subtitle", mediaId: null, sourceStartTicks: null, sourceEndTicks: null });
    const lane = track([clip(1, 0, 2, { kind: "subtitle" }), cue], "subtitle");
    expect(trimLimits(cue, "start", lane, FRAME).earliestTicks).toBe(2 * SECOND);
    expect(trimLimits(cue, "end", lane, FRAME).latestTicks).toBe(Number.POSITIVE_INFINITY);
  });

  it("lets pictures and titles grow freely", () => {
    const picture = clip(1, 3, 5, { kind: "image", sourceStartTicks: 0 });
    expect(trimLimits(picture, "start", track([picture]), FRAME).earliestTicks).toBe(0);
    expect(trimLimits(picture, "end", track([picture]), FRAME).latestTicks).toBe(Number.POSITIVE_INFINITY);
  });

  it("lets freeze frames grow freely, though they hold one moment of a file", () => {
    const frozen = clip(1, 3, 2, { kind: "freezeFrame", sourceStartTicks: 50 * SECOND, sourceEndTicks: 50 * SECOND + 1 });
    expect(trimLimits(frozen, "start", track([frozen]), FRAME).earliestTicks).toBe(0);
    expect(trimLimits(frozen, "end", track([frozen]), FRAME).latestTicks).toBe(Number.POSITIVE_INFINITY);
  });
});

describe("cut times", () => {
  it("lists every start and end once, in order", () => {
    expect(cutTimes([track([clip(1, 0, 4), clip(2, 4, 2)]), track([clip(3, 1, 2)], "audio")]).map((ticks) => ticks / SECOND)).toEqual([
      0, 1, 3, 4, 6,
    ]);
  });
});
