import { describe, expect, it } from "vitest";

import type { ClipView, ProjectView, TrackView } from "$desktop/api/types";
import { TICKS_PER_SECOND, ticksPerFrame } from "$desktop/time/ticks";

import {
  TALLEST_LANE_STEP,
  duplicateOverlayRequestOf,
  hasMainPicture,
  moveOnTopRequestOf,
  moveToVideoRequestOf,
  overlayLaneUnderFinger,
  overlayLanesHeightOf,
  overlayLanesOf,
  overlayOf,
  overlayPlacementAt,
  overlayTimesAfterTrim,
  overlayTracksOf,
} from "./overlayLanes";
import { titleOf, titleTracksOf } from "./titleLanes";

const SECOND = TICKS_PER_SECOND;
const THIRTY_FPS = { numerator: 30, denominator: 1 };
const FRAME = ticksPerFrame(THIRTY_FPS);

/** A clip from `start` to `end` seconds, showing its file from `from` to `to` seconds. Only the fields the helpers read are set. */
function clip(id: number, kind: ClipView["kind"], start: number, end: number, file: Partial<ClipView> = {}): ClipView {
  return {
    id,
    trackId: 5,
    kind,
    startTicks: start * SECOND,
    durationTicks: (end - start) * SECOND,
    sourceStartTicks: 0,
    sourceEndTicks: (end - start) * SECOND,
    sourceDurationTicks: (end - start) * SECOND,
    speed: 1,
    direction: "forward",
    speedCurve: null,
    ...file,
  } as ClipView;
}

function track(id: number, kind: TrackView["kind"], clips: ClipView[]): TrackView {
  return { id, kind, name: kind, isMuted: false, hasSound: false, isHidden: false, subtitleStyle: null, clips };
}

function project(tracks: TrackView[]): ProjectView {
  return {
    openingIdentity: 1,
    revision: 1,
    settings: { frameRateNumerator: 30, frameRateDenominator: 1 },
    tracks,
  } as ProjectView;
}

const main = track(1, "video", [clip(2, "video", 0, 4), clip(3, "video", 4, 8)]);
const titles = track(5, "video", [clip(7, "text", 0, 2)]);
const overlays = track(6, "video", [clip(8, "image", 1, 3), clip(9, "video", 5, 7)]);

describe("the tracks above the main one", () => {
  it("are title lanes with titles only, overlay lanes with overlays only", () => {
    const onlyTitles = project([titles, track(3, "subtitle", []), main, track(4, "audio", [])]);
    expect(titleTracksOf(onlyTitles)).toEqual([titles]);
    expect(overlayTracksOf(onlyTitles)).toEqual([]);

    const onlyOverlays = project([overlays, main]);
    expect(titleTracksOf(onlyOverlays)).toEqual([]);
    expect(overlayTracksOf(onlyOverlays)).toEqual([overlays]);
    expect(overlayOf(onlyOverlays, 9)).toEqual({ track: overlays, clip: overlays.clips[1] });
    expect(titleOf(onlyOverlays, 9)).toBeNull();
  });

  it("are both when the project has both, the main track's clips being neither", () => {
    const freeze = track(10, "video", [clip(11, "freezeFrame", 0, 1)]);
    const view = project([titles, freeze, overlays, main]);
    expect(titleTracksOf(view)).toEqual([titles]);
    expect(overlayTracksOf(view)).toEqual([freeze, overlays]);
    expect(overlayOf(view, 2)).toBeNull();
    expect(overlayOf(view, 7)).toBeNull();
  });

  it("are overlay lanes when they mix titles and pictures, whose titles are still titles", () => {
    const mixed = track(6, "video", [clip(8, "image", 1, 3), clip(12, "text", 4, 6)]);
    const view = project([mixed, main]);
    expect(titleTracksOf(view)).toEqual([]);
    expect(overlayTracksOf(view)).toEqual([mixed]);
    expect(titleOf(view, 12)).toEqual({ track: mixed, title: mixed.clips[1] });
    expect(overlayOf(view, 12)).toBeNull();
    expect(overlayOf(view, 8)?.clip.id).toBe(8);
  });

  it("stay title lanes while they are empty", () => {
    const empty = track(5, "video", []);
    expect(titleTracksOf(project([empty, main]))).toEqual([empty]);
  });
});

describe("the overlay lanes", () => {
  it("are laid out under what is above, and a finger finds them with half the gap around", () => {
    const lanes = overlayLanesOf(2, 60);
    expect(lanes).toEqual([
      { top: 68, height: 36 },
      { top: 68 + TALLEST_LANE_STEP, height: 36 },
    ]);
    expect(overlayLaneUnderFinger(67, lanes)).toBe(0);
    expect(overlayLaneUnderFinger(68 + 36 + 1, lanes)).toBe(0);
    expect(overlayLaneUnderFinger(68 + TALLEST_LANE_STEP + 5, lanes)).toBe(1);
    expect(overlayLaneUnderFinger(40, lanes)).toBeNull();
    expect(overlayLaneUnderFinger(400, lanes)).toBeNull();
    expect(overlayLanesOf(0, 60)).toEqual([]);
  });

  it("share one height beyond the third, so that the preview keeps its own", () => {
    expect([1, 2, 3].map(overlayLanesHeightOf)).toEqual([40, 80, 120]);
    for (const count of [4, 5, 6, 7, 8, 9, 10]) {
      expect(overlayLanesHeightOf(count)).toBeLessThanOrEqual(120);
      const lanes = overlayLanesOf(count, 60);
      expect(lanes[0]?.height).toBeGreaterThanOrEqual(10);
      // Every one is found by its middle, and nothing between two lanes is lost.
      lanes.forEach((lane, index) => expect(overlayLaneUnderFinger(lane.top + lane.height / 2, lanes)).toBe(index));
      for (let y = 68; y < 68 + overlayLanesHeightOf(count) - 2; y += 1) {
        expect(overlayLaneUnderFinger(y, lanes)).not.toBeNull();
      }
    }
    // More of them stay wide enough for a finger, and take more room.
    expect(overlayLanesOf(12, 60)[11]).toEqual({ top: 68 + 11 * 12, height: 10 });
  });
});

describe("a new overlay", () => {
  it("starts on the frame the playhead shows, over a video or a photo", () => {
    expect(overlayPlacementAt(project([main]), SECOND + FRAME / 3)).toEqual({ kind: "overlay", startTicks: SECOND });
    expect(hasMainPicture(project([main]))).toBe(true);
    expect(hasMainPicture(project([]))).toBe(false);
    expect(hasMainPicture(project([track(1, "video", [])]))).toBe(false);
    // A title added to an empty project is alone on the bottom video track.
    expect(hasMainPicture(project([titles]))).toBe(false);
  });
});

describe("an overlay's edges", () => {
  /** Two seconds of a ten-second file, from its fourth second, at twice its speed: 1 s on the timeline. */
  const fast = clip(8, "video", 5, 6, {
    sourceStartTicks: 4 * SECOND,
    sourceEndTicks: 6 * SECOND,
    sourceDurationTicks: 10 * SECOND,
    speed: 2,
  });

  it("stop where the file does, at the clip's speed", () => {
    const lane = track(6, "video", [fast]);
    expect(overlayTimesAfterTrim(lane, fast, "start", -4 * SECOND, THIRTY_FPS).startTicks).toBe(3 * SECOND);
    expect(overlayTimesAfterTrim(lane, fast, "end", 4 * SECOND, THIRTY_FPS).endTicks).toBe(8 * SECOND);
    expect(overlayTimesAfterTrim(lane, fast, "end", SECOND, THIRTY_FPS).endTicks).toBe(7 * SECOND);
    expect(overlayTimesAfterTrim(lane, fast, "end", -SECOND / 2, THIRTY_FPS).endTicks).toBe(5.5 * SECOND);
  });

  it("swap the ends of the file when it plays backwards, and never grow along a speed curve", () => {
    const backwards = { ...fast, sourceStartTicks: SECOND, sourceEndTicks: 3 * SECOND, direction: "reversed" } as ClipView;
    const lane = track(6, "video", [backwards]);
    // Before its start come the file's seven later seconds, after its end only the first one.
    expect(overlayTimesAfterTrim(lane, backwards, "start", -4 * SECOND, THIRTY_FPS).startTicks).toBe(1.5 * SECOND);
    expect(overlayTimesAfterTrim(lane, backwards, "end", 4 * SECOND, THIRTY_FPS).endTicks).toBe(6.5 * SECOND);

    const curved = { ...fast, speedCurve: { points: [] } } as unknown as ClipView;
    const curvedLane = track(6, "video", [curved]);
    expect(overlayTimesAfterTrim(curvedLane, curved, "end", SECOND, THIRTY_FPS).endTicks).toBe(6 * SECOND);
    expect(overlayTimesAfterTrim(curvedLane, curved, "start", SECOND / 2, THIRTY_FPS).startTicks).toBe(5.5 * SECOND);
  });

  it("stop against the clips beside them before the file ends", () => {
    const lane = track(6, "video", [clip(20, "image", 0, 4), fast, clip(21, "image", 7, 9)]);
    expect(overlayTimesAfterTrim(lane, fast, "start", -4 * SECOND, THIRTY_FPS).startTicks).toBe(4 * SECOND);
    expect(overlayTimesAfterTrim(lane, fast, "end", 4 * SECOND, THIRTY_FPS).endTicks).toBe(7 * SECOND);
  });

  it("give a photo any length after its start, a freeze frame on both sides", () => {
    const photo = clip(8, "image", 5, 6, { sourceStartTicks: SECOND, sourceEndTicks: 2 * SECOND, sourceDurationTicks: null });
    const lane = track(6, "video", [photo]);
    expect(overlayTimesAfterTrim(lane, photo, "end", 30 * SECOND, THIRTY_FPS).endTicks).toBe(36 * SECOND);
    // The engine counts a photo's time from its file's start, like a video's.
    expect(overlayTimesAfterTrim(lane, photo, "start", -3 * SECOND, THIRTY_FPS).startTicks).toBe(4 * SECOND);

    const frozen = clip(8, "freezeFrame", 5, 6);
    expect(overlayTimesAfterTrim(track(6, "video", [frozen]), frozen, "start", -3 * SECOND, THIRTY_FPS).startTicks).toBe(2 * SECOND);
  });

  it("are whole ticks at any speed", () => {
    const odd = { ...fast, speed: 1.1 } as ClipView;
    const { endTicks } = overlayTimesAfterTrim(track(6, "video", [odd]), odd, "end", 9 * SECOND, THIRTY_FPS);
    expect(Number.isInteger(endTicks)).toBe(true);
  });
});

describe("moving clips between the video and the lanes above it", () => {
  const view = project([titles, overlays, main]);

  it("lays a main clip over the others, unless it is alone", () => {
    expect(moveOnTopRequestOf(view, 2)).toEqual({ type: "moveClipToOverlay", clipId: 2 });
    expect(moveOnTopRequestOf(view, 8)).toBeNull();
    expect(moveOnTopRequestOf(project([track(1, "video", [clip(2, "video", 0, 4)])]), 2)).toBeNull();
  });

  it("copies an overlay with a request of its own", () => {
    expect(duplicateOverlayRequestOf(8)).toEqual({ type: "duplicateOverlay", clipId: 8 });
  });

  it("puts an overlay into the video at the cut nearest the playhead", () => {
    const request = (playheadTicks: number) => moveToVideoRequestOf(view, 8, playheadTicks);
    expect(request(SECOND)).toEqual({ type: "moveOverlayToMain", clipId: 8, beforeClipId: 2 });
    expect(request(3 * SECOND)).toEqual({ type: "moveOverlayToMain", clipId: 8, beforeClipId: 3 });
    expect(request(7 * SECOND)).toEqual({ type: "moveOverlayToMain", clipId: 8, beforeClipId: null });
    expect(moveToVideoRequestOf(view, 7, 0)).toBeNull();
    expect(moveToVideoRequestOf(view, 2, 0)).toBeNull();
  });
});
