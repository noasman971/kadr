import { describe, expect, it, vi } from "vitest";

import type { ClipView, ProjectView, TrackView } from "$desktop/api/types";
import { TICKS_PER_SECOND, ticksPerFrame } from "$desktop/time/ticks";

import { audioTimesAfterTrim } from "../editing/audioLanes";
import { durationAfterTrim, type ClipEdge } from "../editing/mainTrack";
import { titleStartAfterMove, titleTimesAfterTrim } from "../editing/titleLanes";
import { EdgeMagnet, momentsNear, type MagnetPlace, type MovedEdges } from "./edgeMagnet";

const SECOND = TICKS_PER_SECOND;
const THIRTY_FPS = { numerator: 30, denominator: 1 };
const FRAME = ticksPerFrame(THIRTY_FPS);
/** One second is 100 pixels: a pixel is a hundredth of a second. */
const ZOOM = 100;
const PIXEL = SECOND / ZOOM;

const MAIN = 1;
const TITLES = 2;
const SOUNDS = 3;

/** A clip from `start` to `end` (ticks) on track `trackId`, whose file holds nothing more. */
function clip(id: number, trackId: number, start: number, end: number, more: Partial<ClipView> = {}): ClipView {
  return {
    id,
    trackId,
    startTicks: start,
    durationTicks: end - start,
    sourceStartTicks: 0,
    sourceEndTicks: end - start,
    sourceDurationTicks: end - start,
    direction: "forward",
    speed: 1,
    speedCurve: null,
    beats: null,
    ...more,
  } as ClipView;
}

/** The video ends between two frames, as one does after a speed change. */
const VIDEO_END = 10 * SECOND + Math.round(FRAME / 3);
const FIRST_VIDEO = clip(10, MAIN, 0, 4 * SECOND);
const LAST_VIDEO = clip(11, MAIN, 4 * SECOND, VIDEO_END, { sourceDurationTicks: 30 * SECOND });
const TITLE = clip(20, TITLES, 2 * SECOND, 8 * SECOND);
const SOUND = clip(30, SOUNDS, 0, 12 * SECOND, {
  beats: { beatTicks: [5 * SECOND, 6 * SECOND, 7 * SECOND], strengths: [1, 1, 1] },
} as Partial<ClipView>);

function viewOf(titles: ClipView[] = [TITLE], sounds: ClipView[] = [SOUND]): ProjectView {
  const track = (id: number, kind: string, clips: ClipView[]) => ({ id, kind, clips }) as unknown as TrackView;
  return {
    settings: { frameRateNumerator: 30, frameRateDenominator: 1 },
    tracks: [track(TITLES, "video", titles), track(MAIN, "video", [FIRST_VIDEO, LAST_VIDEO]), track(SOUNDS, "audio", sounds)],
  } as unknown as ProjectView;
}

function placeOf(view: ProjectView, playheadTicks = 3 * SECOND, pixelsPerSecond = ZOOM): MagnetPlace {
  return { view, playheadTicks, pixelsPerSecond };
}

/** A finger on the end of `TITLE`, and what it gives once moved by `pixels`. */
function draggedTitleEnd(view = viewOf(), playheadTicks = 3 * SECOND) {
  const click = vi.fn();
  const magnet = new EdgeMagnet(click);
  const track = view.tracks[0] as TrackView;
  const drag = (pixels: number) =>
    magnet.pull({ clip: TITLE, edges: ["end"] }, placeOf(view, playheadTicks), pixels * PIXEL, (moved, isExact) =>
      titleTimesAfterTrim(track, TITLE, "end", moved, THIRTY_FPS, isExact),
    );
  return { magnet, click, drag };
}

describe("an edge dragged on the timeline", () => {
  it("lands exactly where the video ends, with one click", () => {
    const { magnet, click, drag } = draggedTitleEnd();
    drag(150);
    expect(magnet.landedAt).toBeNull();
    expect(drag(193).endTicks).toBe(VIDEO_END);
    expect(magnet.landedAt).toBe(VIDEO_END);
    expect(drag(205).endTicks).toBe(VIDEO_END);
    expect(click).toHaveBeenCalledTimes(1);
  });

  it("holds until the finger is clearly further, then follows it on whole frames", () => {
    const { magnet, drag } = draggedTitleEnd();
    drag(195);
    expect(drag(214).endTicks).toBe(VIDEO_END);
    const left = drag(225).endTicks;
    expect(left).toBeGreaterThan(VIDEO_END);
    expect(left % FRAME).toBe(0);
    expect(magnet.landedAt).toBeNull();
    // Coming back, it takes the edge only when close.
    expect(drag(213).endTicks).not.toBe(VIDEO_END);
    expect(drag(207).endTicks).toBe(VIDEO_END);
  });

  it("clicks again when it lands somewhere else", () => {
    const { click, drag } = draggedTitleEnd();
    drag(195);
    drag(300);
    expect(drag(395).endTicks).toBe(12 * SECOND);
    expect(click).toHaveBeenCalledTimes(2);
  });

  it("ends with the video, not one frame before, when the playhead is on the last frame", () => {
    const lastFrame = 10 * SECOND;
    const { drag } = draggedTitleEnd(viewOf(), lastFrame);
    expect(drag(196).endTicks).toBe(VIDEO_END);
  });

  it("lands on the playhead and on the beats of the music", () => {
    const { drag } = draggedTitleEnd();
    expect(drag(-98).endTicks).toBe(7 * SECOND);
    expect(drag(-495).endTicks).toBe(3 * SECOND);
  });

  it("is not held where it cannot go", () => {
    const next = clip(21, TITLES, 9 * SECOND, 20 * SECOND);
    const { magnet, click, drag } = draggedTitleEnd(viewOf([TITLE, next]));
    // The next title stops it: the end of the video is out of reach.
    expect(drag(196).endTicks).toBe(9 * SECOND);
    expect(magnet.landedAt).toBeNull();
    expect(click).not.toHaveBeenCalled();
    expect(drag(97).endTicks).toBe(9 * SECOND);
    expect(click).toHaveBeenCalledTimes(1);
  });

  it("does not click for staying where it was", () => {
    const aligned = clip(20, TITLES, 2 * SECOND, VIDEO_END);
    const view = viewOf([aligned]);
    const click = vi.fn();
    const magnet = new EdgeMagnet(click);
    const track = view.tracks[0] as TrackView;
    magnet.pull({ clip: aligned, edges: ["end"] }, placeOf(view), 2 * PIXEL, (moved, isExact) =>
      titleTimesAfterTrim(track, aligned, "end", moved, THIRTY_FPS, isExact),
    );
    expect(click).not.toHaveBeenCalled();
    expect(magnet.landedAt).toBeNull();
  });
});

describe("a whole clip moved on its lane", () => {
  it("lands by its end or by its start, and keeps its length", () => {
    const view = viewOf();
    const track = view.tracks[0] as TrackView;
    const magnet = new EdgeMagnet(vi.fn());
    const drag = (pixels: number) =>
      magnet.pull({ clip: TITLE, edges: ["start", "end"] }, placeOf(view, 0), pixels * PIXEL, (moved, isExact) => {
        const startTicks = titleStartAfterMove(track, TITLE, moved, THIRTY_FPS, isExact);
        return { startTicks, endTicks: startTicks + TITLE.durationTicks };
      });
    expect(drag(-195)).toEqual({ startTicks: 0, endTicks: 6 * SECOND });
    // Its start is as close to the cut (4 s) as its end to the end of the video.
    const moved = drag(203);
    expect(moved.endTicks - moved.startTicks).toBe(6 * SECOND);
    expect([4 * SECOND, VIDEO_END - 6 * SECOND]).toContain(moved.startTicks);
  });
});

describe("a trim of the main track", () => {
  function dragged(moved: ClipView, edge: ClipEdge, pixels: number, playheadTicks: number) {
    const view = viewOf([clip(20, TITLES, 2 * SECOND, 8 * SECOND)], [clip(30, SOUNDS, 0, 12 * SECOND)]);
    const magnet = new EdgeMagnet(vi.fn());
    const end = moved.startTicks + moved.durationTicks;
    const times = magnet.pull({ clip: moved, edges: [edge] }, placeOf(view, playheadTicks), pixels * PIXEL, (ticks, isExact) => {
      const lasting = durationAfterTrim(moved, edge, ticks, THIRTY_FPS, isExact);
      return edge === "start" ? { startTicks: end - lasting, endTicks: end } : { startTicks: moved.startTicks, endTicks: moved.startTicks + lasting };
    });
    return { times, landedAt: magnet.landedAt };
  }

  it("ends with the title above and with the sound below", () => {
    expect(dragged(LAST_VIDEO, "end", -196, 0).times.endTicks).toBe(8 * SECOND);
    expect(dragged(LAST_VIDEO, "end", 195, 0).times.endTicks).toBe(12 * SECOND);
  });

  it("is not held by the clips that move with it", () => {
    // The end of the first clip, 1 s before the end of the second one: only the title's end counts.
    expect(dragged(FIRST_VIDEO, "end", -197, 0).landedAt).toBe(2 * SECOND);
    expect(momentsNear({ clip: FIRST_VIDEO, edges: ["end"] }, placeOf(viewOf(), 0), [VIDEO_END], PIXEL)).toEqual([]);
  });

  it("starts at the playhead only: what is cut before it closes up", () => {
    expect(dragged(LAST_VIDEO, "start", 104, 5 * SECOND).times.startTicks).toBe(5 * SECOND);
    expect(dragged(LAST_VIDEO, "start", 396, 5 * SECOND).landedAt).toBeNull();
  });
});

describe("the moments an edge may land on", () => {
  const moved: MovedEdges = { clip: TITLE, edges: ["end"] };

  it("leaves out the beats too close together to be told apart", () => {
    const at = [6 * SECOND];
    expect(momentsNear(moved, placeOf(viewOf(), 0), at, PIXEL)).toEqual([6 * SECOND]);
    expect(momentsNear(moved, placeOf(viewOf(), 0, 20), at, PIXEL)).toEqual([]);
  });

  it("does not make a sound longer than its file", () => {
    const view = viewOf([TITLE], [clip(30, SOUNDS, 0, 7.9 * SECOND)]);
    const sound = view.tracks[2]?.clips[0] as ClipView;
    const magnet = new EdgeMagnet(vi.fn());
    const times = magnet.pull({ clip: sound, edges: ["end"] }, placeOf(view), 10 * PIXEL, (ticks, isExact) =>
      audioTimesAfterTrim(view.tracks[2] as TrackView, sound, "end", ticks, THIRTY_FPS, isExact),
    );
    expect(times.endTicks).toBe(7.9 * SECOND);
    expect(magnet.landedAt).toBeNull();
  });
});
