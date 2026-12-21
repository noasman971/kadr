import { describe, expect, it } from "vitest";

import type { ClipView, LoudnessReport, ProjectView, TrackView } from "$desktop/api/types";
import { TICKS_PER_SECOND } from "$desktop/time/ticks";

import {
  FASTEST_SPEED,
  SLOWEST_SPEED,
  canExtractSound,
  directionRequest,
  fadeRequest,
  fadeSliderMaximumSeconds,
  hasSpeedSettings,
  loudnessOutcomeOf,
  sliderPositionOfSpeed,
  speedAtSliderPosition,
  speedCurveRequest,
  speedRequest,
  volumePercentAt,
  volumeRequest,
  volumeSliderMaximum,
} from "./soundAndSpeed";

const SECOND = TICKS_PER_SECOND;

function clip(id: number, trackId: number, kind: ClipView["kind"], start: number, end: number): ClipView {
  return {
    id,
    trackId,
    kind,
    name: `clip ${id}`,
    startTicks: start * SECOND,
    durationTicks: (end - start) * SECOND,
    hasSound: kind !== "image",
    volume: { value: 1, keyframes: [] },
  } as unknown as ClipView;
}

function track(id: number, kind: TrackView["kind"], clips: ClipView[]): TrackView {
  return { id, kind, name: kind, isMuted: false, hasSound: true, isHidden: false, subtitleStyle: null, clips };
}

const video = clip(1, 1, "video", 0, 4);
const photo = clip(2, 1, "image", 4, 9);
const music = clip(3, 7, "audio", 1, 4);
const view = {
  openingIdentity: 1,
  revision: 1,
  tracks: [track(1, "video", [video, photo]), track(7, "audio", [music])],
} as ProjectView;

describe("the speed slider", () => {
  it("spans the engine's speeds evenly in ratios, 1× near the middle", () => {
    expect(speedAtSliderPosition(0)).toBe(SLOWEST_SPEED);
    expect(speedAtSliderPosition(1)).toBe(FASTEST_SPEED);
    expect(speedAtSliderPosition(sliderPositionOfSpeed(1))).toBe(1);
    expect(speedAtSliderPosition(sliderPositionOfSpeed(2))).toBe(2);
    expect(speedAtSliderPosition(sliderPositionOfSpeed(0.25))).toBe(0.25);
    expect(sliderPositionOfSpeed(1)).toBeCloseTo(0.4536, 3);
  });

  it("keeps out of reach what the engine does not play", () => {
    expect(sliderPositionOfSpeed(100)).toBe(1);
    expect(sliderPositionOfSpeed(0)).toBe(0);
  });
});

describe("speed requests", () => {
  it("make the main track's later clips follow, not a sound lane's", () => {
    expect(speedRequest(view, video, 2)).toEqual({ type: "setClipSpeed", clipId: 1, speed: 2, movesLaterClips: true });
    expect(speedRequest(view, music, 0.5)).toEqual({ type: "setClipSpeed", clipId: 3, speed: 0.5, movesLaterClips: false });
    expect(speedRequest(view, video, 40)).toMatchObject({ speed: FASTEST_SPEED });
  });

  it("set or remove a ready-made curve", () => {
    expect(speedCurveRequest(view, video, "hero")).toEqual({
      type: "setClipSpeedCurve",
      clipId: 1,
      preset: "hero",
      movesLaterClips: true,
    });
    expect(speedCurveRequest(view, video, null)).toEqual({ type: "setClipSpeedCurve", clipId: 1, movesLaterClips: true });
  });

  it("play backwards with the sound, or forwards", () => {
    expect(directionRequest(video, true)).toEqual({ type: "setClipDirection", clipId: 1, direction: "reversed" });
    expect(directionRequest(video, false)).toEqual({ type: "setClipDirection", clipId: 1, direction: "forward" });
  });

  it("apply to videos and sounds, not photos", () => {
    expect(hasSpeedSettings(video)).toBe(true);
    expect(hasSpeedSettings(music)).toBe(true);
    expect(hasSpeedSettings(photo)).toBe(false);
  });
});

describe("sound settings", () => {
  it("read the volume at the playhead, keyframes included", () => {
    const animated = {
      ...video,
      volume: {
        value: 1,
        keyframes: [
          { offsetTicks: 0, value: 0, curve: { type: "linear" } },
          { offsetTicks: 2 * SECOND, value: 1, curve: { type: "linear" } },
        ],
      },
    } as ClipView;
    expect(volumePercentAt(video, 3 * SECOND)).toBe(100);
    expect(volumePercentAt(animated, 1 * SECOND)).toBe(50);
    expect(volumePercentAt(animated, -5 * SECOND)).toBe(0);
  });

  it("set the volume as a multiplier at the playhead", () => {
    expect(volumeRequest(video, 150, 2 * SECOND)).toEqual({
      type: "setClipValue",
      clipId: 1,
      value: "volume",
      amount: 1.5,
      timeTicks: 2 * SECOND,
    });
    expect(volumeSliderMaximum(120)).toBe(200);
    expect(volumeSliderMaximum(340)).toBe(340);
  });

  it("set one fade, in ticks, the other staying", () => {
    expect(fadeRequest(video, "in", 1.5)).toEqual({
      type: "setSoundFades",
      clipId: 1,
      changes: { fadeInTicks: 1.5 * SECOND },
    });
    expect(fadeRequest(video, "out", 0)).toEqual({ type: "setSoundFades", clipId: 1, changes: { fadeOutTicks: 0 } });
    expect(fadeSliderMaximumSeconds(video)).toBe(4);
    expect(fadeSliderMaximumSeconds(clip(9, 1, "video", 0, 30))).toBe(10);
  });

  it("move only a main-track video's sound to a lane of its own", () => {
    expect(canExtractSound(view, video)).toBe(true);
    expect(canExtractSound(view, music)).toBe(false);
    expect(canExtractSound(view, { ...video, hasSound: false } as ClipView)).toBe(false);
  });

  it("say what evening out the loudness did", () => {
    const report = (loudnessLufs: number | null, isLimited: boolean, changed: number): LoudnessReport => ({
      clips: [
        {
          clipId: 1,
          loudnessLufs,
          volumeFactor: null,
          loudnessAfterLufs: null,
          isLimitedByMaximumVolume: isLimited,
        },
      ],
      changedClipCount: changed,
    });
    expect(loudnessOutcomeOf(report(-20, false, 1), 1)).toBe("evenedOut");
    expect(loudnessOutcomeOf(report(-14, false, 0), 1)).toBe("alreadyEven");
    expect(loudnessOutcomeOf(report(-50, true, 1), 1)).toBe("limited");
    expect(loudnessOutcomeOf(report(null, false, 0), 1)).toBe("silent");
    expect(loudnessOutcomeOf(report(-20, false, 1), 2)).toBe("silent");
  });
});
