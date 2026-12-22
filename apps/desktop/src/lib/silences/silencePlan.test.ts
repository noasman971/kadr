import { describe, expect, it } from "vitest";

import type { ClipView, SilencePlan } from "../api/types";
import { TICKS_PER_SECOND } from "../time/ticks";
import {
  DEFAULT_SILENCE_SEARCH_SETTINGS,
  clampedSetting,
  clipStretches,
  removableCuts,
  silenceSearchKey,
} from "./silencePlan";

const SECOND = TICKS_PER_SECOND;

/** A 20 s audio clip starting at `startSeconds` on the timeline. */
function audioClip(startSeconds: number): ClipView {
  const property = { value: 1, keyframes: [] };
  return {
    id: 4,
    trackId: 1,
    kind: "audio",
    name: "interview",
    startTicks: startSeconds * SECOND,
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
    hasPicture: false,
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

describe("the strip of a clip", () => {
  it("alternates kept and cut stretches that cover the whole clip", () => {
    // A clip from 100 to 1100 ticks, cuts 300–400 and 900–1100 (given out of order).
    const stretches = clipStretches(100, 1000, [
      { startTicks: 900, endTicks: 1100 },
      { startTicks: 300, endTicks: 400 },
    ]);
    const expected = [
      { isCut: false, startFraction: 0, widthFraction: 0.2 },
      { isCut: true, startFraction: 0.2, widthFraction: 0.1 },
      { isCut: false, startFraction: 0.3, widthFraction: 0.5 },
      { isCut: true, startFraction: 0.8, widthFraction: 0.2 },
    ];
    expect(stretches).toHaveLength(expected.length);
    stretches.forEach((stretch, index) => {
      const wanted = expected[index];
      expect(stretch.isCut).toBe(wanted?.isCut);
      expect(stretch.startFraction).toBeCloseTo(wanted?.startFraction ?? Number.NaN);
      expect(stretch.widthFraction).toBeCloseTo(wanted?.widthFraction ?? Number.NaN);
    });
  });

  it("clips cuts to the clip and merges overlapping ones", () => {
    const stretches = clipStretches(0, 100, [
      { startTicks: -50, endTicks: 10 },
      { startTicks: 40, endTicks: 60 },
      { startTicks: 50, endTicks: 70 },
    ]);
    expect(stretches.map((stretch) => stretch.isCut)).toEqual([true, false, true, false]);
    expect(stretches[2]?.startFraction).toBeCloseTo(0.4);
    expect(stretches[2]?.widthFraction).toBeCloseTo(0.3);
  });

  it("is empty for an empty clip and whole without cuts", () => {
    expect(clipStretches(0, 0, [])).toEqual([]);
    expect(clipStretches(5, 10, [])).toEqual([{ isCut: false, startFraction: 0, widthFraction: 1 }]);
  });
});

describe("settings", () => {
  it("are kept inside the dialog's limits", () => {
    expect(clampedSetting("thresholdInDecibels", -120)).toBe(-80);
    expect(clampedSetting("keptPauseInSeconds", 3)).toBe(2);
    expect(clampedSetting("minimumSilenceInSeconds", Number.NaN)).toBe(
      DEFAULT_SILENCE_SEARCH_SETTINGS.minimumSilenceInSeconds,
    );
  });
});

describe("removing the silences found", () => {
  // Found on the clip at 10 s: silences from 13 to 14 s and from 20 to 21 s.
  const plan: SilencePlan = {
    cuts: [
      { startTicks: 13 * SECOND, endTicks: 14 * SECOND },
      { startTicks: 20 * SECOND, endTicks: 21 * SECOND },
    ],
    removedTicks: 2 * SECOND,
    wholeClipIsSilent: false,
  };
  const plannedKey = silenceSearchKey(DEFAULT_SILENCE_SEARCH_SETTINGS, audioClip(10));

  it("sends the cuts while the clip is where it was searched", () => {
    const currentKey = silenceSearchKey({ ...DEFAULT_SILENCE_SEARCH_SETTINGS }, audioClip(10));
    expect(removableCuts(plan, plannedKey, currentKey)).toEqual(plan.cuts);
  });

  it("sends nothing once the clip moved, though the old cuts still fall inside it", () => {
    // Claude closed a gap before it: the clip now starts at 8 s, and the cuts
    // would land 2 s after each silence, in the middle of the words.
    const movedKey = silenceSearchKey(DEFAULT_SILENCE_SEARCH_SETTINGS, audioClip(8));
    expect(removableCuts(plan, plannedKey, movedKey)).toBeNull();
  });

  it("sends nothing for other settings, an empty plan or a clip that is gone", () => {
    const otherSettings = { ...DEFAULT_SILENCE_SEARCH_SETTINGS, thresholdInDecibels: -30 };
    expect(removableCuts(plan, plannedKey, silenceSearchKey(otherSettings, audioClip(10)))).toBeNull();
    expect(removableCuts({ ...plan, cuts: [] }, plannedKey, plannedKey)).toBeNull();
    expect(removableCuts(plan, plannedKey, null)).toBeNull();
    expect(removableCuts(null, null, plannedKey)).toBeNull();
  });
});
