import { describe, expect, it } from "vitest";

import type { ClipView, ProjectView, TrackView } from "../api/types";
import { blurTargetClip } from "./blurTarget";

const SECOND = 705_600_000;

function clip(id: number, kind: ClipView["kind"], startSeconds: number, durationSeconds: number): ClipView {
  const property = { value: 1, keyframes: [] };
  return {
    id,
    trackId: 1,
    kind,
    name: `clip ${id}`,
    startTicks: startSeconds * SECOND,
    durationTicks: durationSeconds * SECOND,
    mediaId: 1,
    sourceStartTicks: 0,
    sourceEndTicks: durationSeconds * SECOND,
    sourceDurationTicks: durationSeconds * SECOND,
    speed: 1,
    direction: "forward",
    speedCurve: null,
    sourceTimeMap: null,
    keepsPitch: true,
    hasPicture: kind !== "audio",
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
  };
}

function track(id: number, clips: ClipView[], overrides: Partial<TrackView> = {}): TrackView {
  return { id, kind: "video", name: `Video ${id}`, isMuted: false, hasSound: false, isHidden: false, subtitleStyle: null, clips, ...overrides };
}

function project(tracks: TrackView[]): ProjectView {
  return {
    openingIdentity: 1,
    revision: 1,
    name: "p",
    filePath: "p.kadr",
    saveFailure: null,
    settings: {
      canvasWidth: 1920,
      canvasHeight: 1080,
      frameRateNumerator: 30,
      frameRateDenominator: 1,
      audioSampleRate: 48_000,
      backgroundColor: "#000000FF",
    },
    adoptsFirstVideoFormat: false,
    durationTicks: 10 * SECOND,
    media: [],
    tracks,
    undoLabel: null,
    redoLabel: null,
  };
}

describe("the clip to blur", () => {
  const view = project([
    track(2, [clip(20, "video", 0, 4), clip(21, "text", 4, 2)]),
    track(1, [clip(10, "video", 0, 10)]),
    track(3, [clip(30, "audio", 0, 10)], { kind: "audio" }),
  ]);

  it("is the top video under the playhead", () => {
    expect(blurTargetClip(view, [], 1 * SECOND)?.id).toBe(20);
    expect(blurTargetClip(view, [], 5 * SECOND)?.id).toBe(10);
  });

  it("is the selected video when it shows at the playhead", () => {
    expect(blurTargetClip(view, [10], 1 * SECOND)?.id).toBe(10);
    expect(blurTargetClip(view, [21], 5 * SECOND)?.id).toBe(10);
  });

  it("ignores hidden tracks, titles and sounds", () => {
    const hidden = project([track(2, [clip(20, "video", 0, 4)], { isHidden: true }), track(3, [clip(30, "audio", 0, 10)], { kind: "audio" })]);
    expect(blurTargetClip(hidden, [], 1 * SECOND)).toBeNull();
    expect(blurTargetClip(view, [], 11 * SECOND)).toBeNull();
  });
});
