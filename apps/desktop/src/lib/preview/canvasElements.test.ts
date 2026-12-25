import { describe, expect, it } from "vitest";

import type { ClipOverlay, ClipView, ProjectView, TitleOverlay, TrackView } from "../api/types";
import { elementsShownAt, placedClip, placeOf, type PlaceQuestions } from "./canvasElements";

const ask: PlaceQuestions = {
  getTitleOverlay: async (clipId) =>
    ({
      clipId,
      pictureWidth: 400,
      pictureHeight: 100,
      pictureToCanvas: [1, 0, 0, 1, 10, 20],
      restingBounds: [10, 60, 410, 160],
    }) as TitleOverlay,
  getClipOverlay: async (clipId) => {
    if (clipId === 99) {
      throw new Error("its file cannot be read");
    }
    return {
      clipId,
      sourceToCanvas: [2, 0, 0, 2, 0, 0],
      visibleSource: [0, 0, 640, 360],
      restingBounds: [0, 0, 1280, 720],
    } as unknown as ClipOverlay;
  },
};

function clip(id: number, kind: ClipView["kind"], startTicks: number, durationTicks: number, hasPicture = true): ClipView {
  return { id, kind, startTicks, durationTicks, hasPicture } as unknown as ClipView;
}

function viewOf(...tracks: Array<Partial<TrackView>>): ProjectView {
  return { tracks: tracks.map((track) => ({ kind: "video", isHidden: false, ...track })) } as unknown as ProjectView;
}

describe("what shows on the canvas", () => {
  const view = viewOf(
    { clips: [clip(1, "text", 0, 100)] },
    { clips: [clip(2, "video", 0, 50), clip(3, "video", 50, 50)] },
    { clips: [clip(4, "video", 0, 100)], isHidden: true },
    { clips: [clip(5, "subtitle", 0, 100)], kind: "subtitle" },
    { clips: [clip(6, "video", 0, 100)] },
    { clips: [clip(7, "audio", 0, 100, false)], kind: "audio" },
  );

  it("is each track's clip at that moment, the top one first, without hidden tracks, subtitles and sounds", async () => {
    expect((await elementsShownAt(view, 20, ask)).map(({ clipId }) => clipId)).toEqual([1, 2, 6]);
    expect((await elementsShownAt(view, 50, ask)).map(({ clipId }) => clipId)).toEqual([1, 3, 6]);
    expect(await elementsShownAt(view, 100, ask)).toEqual([]);
  });

  it("leaves out a clip whose place cannot be known", async () => {
    expect((await elementsShownAt(viewOf({ clips: [clip(99, "video", 0, 100)] }, { clips: [clip(6, "video", 0, 100)] }), 0, ask)).map(({ clipId }) => clipId)).toEqual([6]);
  });
});

describe("where a clip is", () => {
  it("is its visible part, after the crop, and the place it rests at", async () => {
    const cropped = {
      clipId: 8,
      sourceToCanvas: [2, 0, 0, 2, 100, 50],
      visibleSource: [10, 20, 110, 70],
      restingBounds: [20, 90, 220, 190],
    } as unknown as ClipOverlay;
    const resting = { left: 20, top: 90, right: 220, bottom: 190 };
    expect(placedClip(cropped)).toEqual({ clipId: 8, matrix: [2, 0, 0, 2, 120, 90], width: 100, height: 50, resting });
    const title = await placeOf(clip(1, "text", 0, 100), 0, ask);
    expect(title).toMatchObject({ matrix: [1, 0, 0, 1, 10, 20], resting: { left: 10, top: 60, right: 410, bottom: 160 } });
  });

  it("is nowhere for a sound", async () => {
    expect(await placeOf(clip(7, "audio", 0, 100, false), 0, ask)).toBeNull();
  });
});
