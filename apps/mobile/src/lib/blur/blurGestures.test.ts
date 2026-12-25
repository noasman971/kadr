import { describe, expect, it } from "vitest";

import type { ClipOverlay } from "$desktop/api/types";

import {
  boxAroundTap,
  canFollow,
  gestureStartingAt,
  regionDuringGesture,
  sourcePixelsPerCanvasPixel,
  sourcePointOf,
} from "./blurGestures";

/** A 1920 × 1080 video shown at half its size, 40 canvas pixels from the left. */
function overlay(changes: Partial<ClipOverlay> = {}): ClipOverlay {
  return {
    clipId: 1,
    sourceWidth: 1920,
    sourceHeight: 1080,
    sourceTimeTicks: 0,
    sourceToCanvas: [0.5, 0, 0, 0.5, 40, 0],
    visibleSource: [0, 0, 1920, 1080],
    restingBounds: [40, 0, 1000, 540],
    minimumRegionSide: 16,
    blurBoxes: [],
    ...changes,
  };
}

describe("from the canvas to the source", () => {
  it("undoes the clip's placement", () => {
    expect(sourcePointOf(overlay(), { x: 540, y: 270 })).toEqual({ x: 1000, y: 540 });
    expect(sourcePixelsPerCanvasPixel(overlay())).toBeCloseTo(2);
  });

  it("finds nothing on a clip scaled to nothing", () => {
    expect(sourcePointOf(overlay({ sourceToCanvas: [0, 0, 0, 0, 10, 10] }), { x: 1, y: 1 })).toBeNull();
  });
});

describe("a finger on the box", () => {
  const box = { left: 100, top: 100, width: 200, height: 100 };

  it("takes the nearest corner within reach", () => {
    expect(gestureStartingAt({ x: 290, y: 195 }, box, 20)).toEqual({ kind: "resize", handle: "se", region: box });
    expect(gestureStartingAt({ x: 95, y: 104 }, box, 20)).toEqual({ kind: "resize", handle: "nw", region: box });
  });

  it("leaves the middle of a small box to moving it", () => {
    // 30 source pixels of reach, but the box is 60 wide: corners reach 18.
    const small = { left: 100, top: 100, width: 60, height: 80 };
    expect(gestureStartingAt({ x: 112, y: 112 }, small, 30).kind).toBe("resize");
    expect(gestureStartingAt({ x: 120, y: 120 }, small, 30).kind).toBe("move");
  });

  it("moves the box from inside and draws a new one elsewhere", () => {
    expect(gestureStartingAt({ x: 200, y: 150 }, box, 20).kind).toBe("move");
    expect(gestureStartingAt({ x: 600, y: 600 }, box, 20)).toEqual({ kind: "draw", start: { x: 600, y: 600 } });
    expect(gestureStartingAt({ x: 200, y: 150 }, null, 20).kind).toBe("draw");
  });

  it("keeps the box inside the visible picture", () => {
    const shown = overlay({ visibleSource: [0, 0, 1000, 1000] });
    expect(regionDuringGesture({ kind: "draw", start: { x: 900, y: 900 } }, { x: 1200, y: 950 }, shown)).toEqual({
      left: 900,
      top: 900,
      width: 100,
      height: 50,
    });
    const moved = regionDuringGesture({ kind: "move", start: { x: 200, y: 150 }, region: box }, { x: 1900, y: 150 }, shown);
    expect(moved).toEqual({ left: 800, top: 100, width: 200, height: 100 });
    const resized = regionDuringGesture({ kind: "resize", handle: "se", region: box }, { x: 50, y: 50 }, shown);
    expect(resized.width).toBeGreaterThan(0);
    expect(resized.height).toBeGreaterThan(0);
  });
});

describe("a tap", () => {
  it("gives a square a quarter of the shorter side, inside the picture", () => {
    expect(boxAroundTap({ x: 960, y: 540 }, overlay())).toEqual({ left: 825, top: 405, width: 270, height: 270 });
    expect(boxAroundTap({ x: 10, y: 1075 }, overlay())).toEqual({ left: 0, top: 810, width: 270, height: 270 });
  });

  it("gives a smaller square on a zoomed picture", () => {
    expect(boxAroundTap({ x: 960, y: 540 }, overlay(), 2)).toEqual({ left: 892.5, top: 472.5, width: 135, height: 135 });
  });

  it("is never smaller than the tracker needs", () => {
    const tiny = overlay({ visibleSource: [0, 0, 40, 40], minimumRegionSide: 16 });
    expect(boxAroundTap({ x: 20, y: 20 }, tiny).width).toBe(16);
  });
});

it("follows only a box large enough", () => {
  expect(canFollow({ left: 0, top: 0, width: 15, height: 40 }, overlay())).toBe(false);
  expect(canFollow({ left: 0, top: 0, width: 16, height: 16 }, overlay())).toBe(true);
  expect(canFollow(null, overlay())).toBe(false);
  expect(canFollow({ left: 0, top: 0, width: 16, height: 16 }, null)).toBe(false);
});
