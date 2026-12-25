import { describe, expect, it } from "vitest";

import type { AffineMatrix } from "../blur/sourceMapping";
import { placeHandlesOf as handlesOrNothing, type PlaceHandles } from "./placeHandles";

const AREA = { width: 640, height: 360 };

function placeHandlesOf(...place: Parameters<typeof handlesOrNothing>): PlaceHandles {
  const handles = handlesOrNothing(...place);
  if (!handles) {
    throw new Error("no handles");
  }
  return handles;
}

describe("the handles around what is chosen", () => {
  it("stand at the corners, and above for turning", () => {
    const { outline, corners, turn, turnFrom } = placeHandlesOf([1, 0, 0, 1, 200, 150], 200, 60, 0, AREA);
    expect(outline).toEqual([
      { x: 200, y: 150 },
      { x: 400, y: 150 },
      { x: 400, y: 210 },
      { x: 200, y: 210 },
    ]);
    expect(corners.map(({ point }) => point)).toEqual(outline);
    expect(corners.map(({ cursor }) => cursor)).toEqual(["nwse-resize", "nesw-resize", "nwse-resize", "nesw-resize"]);
    expect(turnFrom).toEqual({ x: 300, y: 150 });
    expect(turn).toEqual({ x: 300, y: 126 });
  });

  it("stay inside the picture for a video that fills it", () => {
    const { corners, turn } = placeHandlesOf([1 / 3, 0, 0, 1 / 3, 0, 0], 1920, 1080, 0, AREA);
    expect(corners.map(({ point }) => point)).toEqual([
      { x: 7, y: 7 },
      { x: 633, y: 7 },
      { x: 633, y: 353 },
      { x: 7, y: 353 },
    ]);
    expect(turn).toEqual({ x: 320, y: 31 });
  });

  it("are not there for an element out of the picture: alone on its edge, they would hold nothing seen", () => {
    expect(handlesOrNothing([1, 0, 0, 1, 200, 500], 200, 60, 0, AREA)).toBeNull();
    expect(handlesOrNothing([1, 0, 0, 1, -200, 100], 200, 60, 0, AREA)).toBeNull();
    // A few pixels of it still show.
    expect(placeHandlesOf([1, 0, 0, 1, 200, 355], 200, 60, 0, AREA).corners[0]?.point).toEqual({ x: 200, y: 353 });
  });

  it("leave room in the middle of a small title", () => {
    const { corners, turn } = placeHandlesOf([1, 0, 0, 1, 300, 170], 40, 10, 0, AREA);
    expect(corners.map(({ point }) => point.y)).toEqual([159, 159, 191, 191]);
    expect(corners.map(({ point }) => point.x)).toEqual([300, 340, 340, 300]);
    expect(turn.y).toBe(135);
  });

  it("turn with the picture", () => {
    // A quarter turn clockwise: its own top is on the right.
    const { turn, corners } = placeHandlesOf([0, 1, -1, 0, 330, 100], 200, 60, 90, AREA);
    expect(turn.x).toBeCloseTo(354);
    expect(turn.y).toBeCloseTo(200);
    expect(corners[0]?.point.x).toBeCloseTo(330);
    expect(corners[0]?.point.y).toBeCloseTo(100);
  });

  it("keep the round one above a picture mirrored top to bottom", () => {
    const mirrored: AffineMatrix = [1, 0, 0, -1, 200, 210];
    expect(placeHandlesOf(mirrored, 200, 60, 0, AREA).turn).toEqual({ x: 300, y: 126 });
  });
});
