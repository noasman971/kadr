import { describe, expect, it } from "vitest";

import type { ClipView, ProjectView, TrackedBlurView } from "../api/types";
import {
  isInUnsureRangeOf,
  namesOfBlurs,
  nextUnsureMoment,
  rangeOnClipBox,
  unsureMoments,
  unsureRangeDescriptionKey,
  unsureRangesOfClip,
} from "./unsureMoments";

const SECOND = 705_600_000;

function blur(effectId: number, ranges: Array<[number, number]>, isEnabled = true): TrackedBlurView {
  return {
    effectId,
    isEnabled,
    settings: { style: "blur", strength: 30, maskColor: "#000000", shape: "ellipse", marginInPercent: 20 },
    correctionCount: 0,
    handPlacedBoxes: [],
    offRanges: [],
    unsureRanges: ranges.map(([start, end]) => ({
      startTicks: start * SECOND,
      endTicks: end * SECOND,
      confidence: "lost",
      framesNeverAnalysed: "none",
    })),
  };
}

function clip(id: number, trackedBlurs: TrackedBlurView[]): ClipView {
  const property = { value: 1, keyframes: [] };
  return {
    id,
    trackId: 1,
    kind: "video",
    name: `clip ${id}`,
    startTicks: 0,
    durationTicks: 20 * SECOND,
    mediaId: 1,
    sourceStartTicks: 0,
    sourceEndTicks: 20 * SECOND,
    sourceDurationTicks: 20 * SECOND,
    speed: 1,
    direction: "forward",
    speedCurve: null,
    sourceTimeMap: null,
    keepsPitch: true,
    hasPicture: true,
    hasSound: false,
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
    trackedBlurs,
    stabilization: null,
    textAnimations: null,
    effectCount: trackedBlurs.length,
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

function project(clips: ClipView[]): ProjectView {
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
    durationTicks: 20 * SECOND,
    media: [],
    tracks: [{ id: 1, kind: "video", name: "Video 1", isMuted: false, hasSound: false, isHidden: false, subtitleStyle: null, clips }],
    undoLabel: null,
    redoLabel: null,
  };
}

describe("moments to check", () => {
  const view = project([
    clip(1, [blur(10, [[8, 9]]), blur(11, [[2, 4]]), blur(12, [[5, 6]], false)]),
    clip(2, [blur(20, [[3, 3.5]])]),
  ]);

  it("are listed in time order, without turned-off blurs", () => {
    expect(unsureMoments(view).map((moment) => [moment.clipId, moment.startTicks / SECOND])).toEqual([
      [1, 2],
      [2, 3],
      [1, 8],
    ]);
    expect(unsureMoments(view, 2)).toHaveLength(1);
    expect(unsureMoments(view)[0]?.middleTicks).toBe(3 * SECOND);
  });

  it("go on after the playhead, then round to the first", () => {
    expect(nextUnsureMoment(view, 0)?.startTicks).toBe(2 * SECOND);
    // Inside the first moment: the next one.
    expect(nextUnsureMoment(view, 3 * SECOND - 1)?.clipId).toBe(2);
    expect(nextUnsureMoment(view, 8.5 * SECOND)?.startTicks).toBe(2 * SECOND);
    expect(nextUnsureMoment(view, 0, 2)?.clipId).toBe(2);
    expect(nextUnsureMoment(project([clip(3, [])]), 0)).toBeNull();
  });
});

describe("stretches to check on one clip", () => {
  it("have a key of their own when two blurs are unsure from the same moment", () => {
    // Both faces lost at the same cut; the third blur is off.
    const blurs = [blur(10, [[0, 1], [4, 5]]), blur(11, [[0, 1]]), blur(12, [[0, 1]], false)];
    const ranges = unsureRangesOfClip(clip(1, blurs));
    expect(ranges.map((stretch) => [stretch.effectId, stretch.range.startTicks / SECOND])).toEqual([
      [10, 0],
      [10, 4],
      [11, 0],
    ]);
    expect(new Set(ranges.map((stretch) => stretch.key)).size).toBe(ranges.length);
  });
});

describe("stretches in a clip's handles", () => {
  // The clip runs from 0 s to 20 s; the next clip's entry shows it for 1 s
  // past its end, where its blur was unsure too.
  const shown = clip(1, [blur(10, [[19.5, 20.5], [20.2, 20.8]])]);

  it("are moments to check where they show, past the cut", () => {
    expect(isInUnsureRangeOf(shown, 20.5 * SECOND)).toBe(true);
    expect(isInUnsureRangeOf(shown, 20.9 * SECOND)).toBe(false);
    expect(nextUnsureMoment(project([shown]), 20 * SECOND)?.middleTicks).toBe(20.5 * SECOND);
  });

  it("are drawn on the clip's box, at its edge when wholly past it", () => {
    const [across, past] = unsureRangesOfClip(shown).map(({ range }) => rangeOnClipBox(shown, range));
    expect(across).toEqual({ startTicks: 19.5 * SECOND, endTicks: 20 * SECOND });
    expect(past).toEqual({ startTicks: 20 * SECOND, endTicks: 20 * SECOND });
  });
});

describe("the tooltip of a stretch to check", () => {
  const range = { startTicks: 0, endTicks: SECOND, framesNeverAnalysed: "none" } as const;

  it("says what the tracker found, or that the blur never analysed those frames", () => {
    expect(unsureRangeDescriptionKey({ ...range, confidence: "uncertain" })).toBe("blur.rangeUncertain");
    expect(unsureRangeDescriptionKey({ ...range, confidence: "lost" })).toBe("blur.rangeLost");
    // Shown since by a transition set later: never looked at, not lost by the tracker.
    expect(unsureRangeDescriptionKey({ ...range, confidence: "lost", framesNeverAnalysed: "all" })).toBe(
      "blur.rangeNeverAnalysed",
    );
  });

  it("says both when the tracker's unsure end is listed with the frames never analysed past it", () => {
    // One lost stretch, as Claude lists it: only part of it was never analysed.
    expect(unsureRangeDescriptionKey({ ...range, confidence: "lost", framesNeverAnalysed: "part" })).toBe(
      "blur.rangePartlyNeverAnalysed",
    );
  });
});

describe("the blurs a notice names", () => {
  const view = project([clip(1, [blur(10, []), blur(11, [])]), clip(2, [blur(20, [])])]);

  it("are named by their clip and numbered as the Blur section numbers them", () => {
    expect(
      namesOfBlurs(view, [
        { clipId: 1, effectId: 11 },
        { clipId: 2, effectId: 20 },
      ]),
    ).toEqual([
      { clipName: "clip 1", blurNumber: 2 },
      { clipName: "clip 2", blurNumber: 1 },
    ]);
  });

  it("leave out a blur or a clip no longer there", () => {
    expect(
      namesOfBlurs(view, [
        { clipId: 1, effectId: 20 },
        { clipId: 3, effectId: 30 },
      ]),
    ).toEqual([]);
  });
});
