import { describe, expect, it } from "vitest";

import type { ClipView, ProjectView, TrackView } from "$desktop/api/types";
import { TICKS_PER_SECOND, ticksPerFrame } from "$desktop/time/ticks";

import {
  clipAt,
  deleteRequestOf,
  durationAfterTrim,
  frameRateOf,
  lastFrameStartOf,
  mainTrackOf,
  rippleTrimRequestOf,
  splitRequestAt,
} from "./mainTrack";

const SECOND = TICKS_PER_SECOND;
const THIRTY_FPS = { numerator: 30, denominator: 1 };
const FRAME = ticksPerFrame(THIRTY_FPS);

/**
 * A video clip of a 10 s file, showing `sourceStart` to `sourceEnd` seconds of
 * it from `start` on the timeline. Only the fields the helpers read are set.
 */
function videoClip(id: number, start: number, sourceStart: number, sourceEnd: number, fields: Partial<ClipView> = {}): ClipView {
  return {
    id,
    trackId: 1,
    kind: "video",
    name: "beach.mp4",
    startTicks: start * SECOND,
    durationTicks: (sourceEnd - sourceStart) * SECOND,
    mediaId: 1,
    sourceStartTicks: sourceStart * SECOND,
    sourceEndTicks: sourceEnd * SECOND,
    sourceDurationTicks: 10 * SECOND,
    speed: 1,
    direction: "forward",
    speedCurve: null,
    ...fields,
  } as ClipView;
}

function track(id: number, kind: TrackView["kind"], clips: ClipView[]): TrackView {
  return { id, kind, name: kind, isMuted: false, hasSound: true, isHidden: false, subtitleStyle: null, clips };
}

function project(tracks: TrackView[]): ProjectView {
  return {
    openingIdentity: 1,
    revision: 1,
    settings: { canvasWidth: 1080, canvasHeight: 1920, frameRateNumerator: 30, frameRateDenominator: 1 },
    tracks,
  } as ProjectView;
}

describe("the main track", () => {
  it("is the bottom video track", () => {
    const top = track(2, "video", []);
    const bottom = track(1, "video", [videoClip(1, 0, 0, 4)]);
    const view = project([top, bottom, track(3, "audio", [])]);
    expect(mainTrackOf(view)).toBe(bottom);
    expect(mainTrackOf(project([track(3, "audio", [])]))).toBeNull();
    expect(frameRateOf(view)).toEqual(THIRTY_FPS);
  });

  it("gives a clip's end to the next clip", () => {
    const first = videoClip(1, 0, 0, 4);
    const second = videoClip(2, 4, 4, 6);
    const main = track(1, "video", [first, second]);
    expect(clipAt(main, 0)).toBe(first);
    expect(clipAt(main, 4 * SECOND - 1)).toBe(first);
    expect(clipAt(main, 4 * SECOND)).toBe(second);
    expect(clipAt(main, 6 * SECOND)).toBeNull();
  });

  it("stops the playhead on the last frame's start", () => {
    const view = { ...project([]), durationTicks: 13 * SECOND };
    expect(lastFrameStartOf(view)).toBe(13 * SECOND - FRAME);
    expect(lastFrameStartOf({ ...view, durationTicks: 0 })).toBe(0);
  });
});

describe("splitting at the playhead", () => {
  const view = project([track(1, "video", [videoClip(1, 0, 0, 4), videoClip(2, 4, 4, 6)])]);

  it("cuts the clip under the playhead at the frame it shows", () => {
    expect(splitRequestAt(view, SECOND + FRAME / 2)).toEqual({ type: "splitClips", clipIds: [1], timeTicks: SECOND });
  });

  it("cuts nothing on a clip's first frame or past the end", () => {
    expect(splitRequestAt(view, 4 * SECOND + FRAME / 3)).toBeNull();
    expect(splitRequestAt(view, 0)).toBeNull();
    expect(splitRequestAt(view, 7 * SECOND)).toBeNull();
  });
});

describe("trimming with the rest of the track following", () => {
  const clip = videoClip(5, 2, 1, 4);

  it("shortens or lengthens by the edge's move, in whole frames", () => {
    // The end moves 0.5 s left: 2.5 s.
    expect(durationAfterTrim(clip, "end", -SECOND / 2, THIRTY_FPS)).toBe(2.5 * SECOND);
    // The start moves 0.5 s right: 2.5 s; a third of a frame more rounds away.
    expect(durationAfterTrim(clip, "start", SECOND / 2 + FRAME / 3, THIRTY_FPS)).toBe(2.5 * SECOND);
  });

  it("stays within the file and at least a frame long", () => {
    // 1 s of the file before the clip, 6 s after it.
    expect(durationAfterTrim(clip, "start", -5 * SECOND, THIRTY_FPS)).toBe(4 * SECOND);
    expect(durationAfterTrim(clip, "end", 20 * SECOND, THIRTY_FPS)).toBe(9 * SECOND);
    expect(durationAfterTrim(clip, "end", -20 * SECOND, THIRTY_FPS)).toBe(FRAME);
  });

  it("does not grow a clip played backwards or at twice the speed beyond its file", () => {
    const reversed = videoClip(6, 0, 1, 4, { direction: "reversed" });
    expect(durationAfterTrim(reversed, "end", 5 * SECOND, THIRTY_FPS)).toBe(3 * SECOND);
    const fast = videoClip(7, 0, 2, 4, { speed: 2, durationTicks: SECOND });
    // 2 s of file before it last 1 s on the timeline at 2×.
    expect(durationAfterTrim(fast, "start", -5 * SECOND, THIRTY_FPS)).toBe(2 * SECOND);
  });

  it("asks the back end only when the length changes", () => {
    expect(rippleTrimRequestOf(clip, "start", 2 * SECOND)).toEqual({
      type: "rippleTrimClip",
      clipId: 5,
      edge: "start",
      durationTicks: 2 * SECOND,
    });
    expect(rippleTrimRequestOf(clip, "end", clip.durationTicks)).toBeNull();
  });
});

describe("deleting", () => {
  it("closes the gap", () => {
    expect(deleteRequestOf(3)).toEqual({ type: "removeClips", clipIds: [3], closeGaps: true });
  });
});
