import { describe, expect, it } from "vitest";

import type { ClipView, ProjectView } from "$desktop/api/types";
import { TICKS_PER_SECOND } from "$desktop/time/ticks";

import { framesAtEdge } from "./cutFrames";

const SECOND = TICKS_PER_SECOND;

function clip(id: number, changes: Partial<ClipView>): ClipView {
  return {
    id,
    trackId: 1,
    kind: "video",
    mediaId: id,
    hasPicture: true,
    startTicks: 0,
    durationTicks: 3 * SECOND,
    sourceStartTicks: SECOND,
    sourceEndTicks: 4 * SECOND,
    speed: 1,
    sourceTimeMap: null,
    transitions: { previousClipId: null, nextClipId: null },
    ...changes,
  } as unknown as ClipView;
}

const FIRST = clip(1, { transitions: { previousClipId: null, nextClipId: 2 } as ClipView["transitions"] });
const SECOND_CLIP = clip(2, { transitions: { previousClipId: 1, nextClipId: null } as ClipView["transitions"] });
const VIEW = {
  media: [
    { id: 1, filePath: "/a.mp4", width: 1080, height: 1920 },
    { id: 2, filePath: "/b.mp4", width: 1920, height: 800 },
  ],
  tracks: [{ id: 1, kind: "video", clips: [FIRST, SECOND_CLIP] }],
} as unknown as ProjectView;

describe("the pictures on each side of an edge", () => {
  it("are the clip before's last one and the clip after's first one, from either clip", () => {
    const frames = framesAtEdge(VIEW, FIRST, "end");
    expect(frames.leaving).toMatchObject({ mediaId: 1, filePath: "/a.mp4", sourceTimeTicks: 4 * SECOND - 1 });
    expect(frames.arriving).toMatchObject({ mediaId: 2, filePath: "/b.mp4", sourceTimeTicks: SECOND });
    expect(framesAtEdge(VIEW, SECOND_CLIP, "start")).toEqual(frames);
  });

  it("are missing where nothing touches the edge", () => {
    expect(framesAtEdge(VIEW, FIRST, "start").leaving).toBeNull();
    expect(framesAtEdge(VIEW, SECOND_CLIP, "end").arriving).toBeNull();
  });
});
