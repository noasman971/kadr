import { describe, expect, it } from "vitest";

import { boundsOf } from "./alignmentGuides";
import type { PlacedPicture } from "./canvasElements";
import {
  elementHeldAt,
  movedPlacement,
  reachesAcross,
  resizedPlacement,
  topElementAt,
  turnAround,
  turnedPlacement,
  type PlacingKeys,
  type PlacingStart,
} from "./mousePlacing";

const NO_KEY: PlacingKeys = { isFree: false, isSteady: false };
const CTRL: PlacingKeys = { isFree: true, isSteady: false };
const SHIFT: PlacingKeys = { isFree: false, isSteady: true };

/** A `width` × `height` picture around canvas point (`x`, `y`), turned by `degrees`. */
function pictureAround(clipId: number, x: number, y: number, width: number, height: number, degrees = 0): PlacedPicture {
  const cosine = Math.cos((degrees * Math.PI) / 180);
  const sine = Math.sin((degrees * Math.PI) / 180);
  const matrix: PlacedPicture["matrix"] = [
    cosine,
    sine,
    -sine,
    cosine,
    x - (cosine * width) / 2 + (sine * height) / 2,
    y - (sine * width) / 2 - (cosine * height) / 2,
  ];
  return { clipId, matrix, width, height, resting: boundsOf(matrix, width, height) };
}

/** A 400 × 100 title 200 pixels right of the middle of a 1920 × 1080 canvas shown at half its size. */
function startOf(values: Partial<PlacingStart["values"]> = {}, picture = pictureAround(1, 1160, 540, 400, 100)): PlacingStart {
  return {
    picture,
    values: { positionX: 200, positionY: 0, scale: 1, rotation: 0, ...values },
    canvas: { width: 1920, height: 1080 },
    neighbours: [],
    screenScale: 0.5,
  };
}

describe("moving with the mouse", () => {
  it("follows the mouse", () => {
    const { values, guides } = movedPlacement(startOf(), { x: 100, y: -120 }, NO_KEY);
    expect(values).toEqual({ positionX: 300, positionY: -120, scale: 1, rotation: 0 });
    expect(guides).toEqual([]);
  });

  it("lands on the middle of the canvas when it comes close, and shows the guide", () => {
    // 6 pixels of the screen are 12 of the canvas here.
    const { values, guides } = movedPlacement(startOf(), { x: -190, y: 100 }, NO_KEY);
    expect(values.positionX).toBe(0);
    expect(guides).toEqual([{ direction: "upright", at: 960, from: 0, to: 1080 }]);
    expect(movedPlacement(startOf(), { x: -186, y: 100 }, NO_KEY).values.positionX).toBe(14);
  });

  it("lands with an edge on the canvas's edge", () => {
    const { values, guides } = movedPlacement(startOf(), { x: 550, y: 100 }, NO_KEY);
    expect(values.positionX).toBe(760);
    expect(guides.map((guide) => guide.at)).toEqual([1920]);
  });

  it("passes freely with Ctrl", () => {
    const { values, guides } = movedPlacement(startOf(), { x: -190, y: 3 }, CTRL);
    expect(values).toMatchObject({ positionX: 10, positionY: 3 });
    expect(guides).toEqual([]);
  });

  it("keeps to the direction it goes most with Shift, not even drawn onto a guide of the other", () => {
    const start = startOf({ positionY: 5 }, pictureAround(1, 1160, 545, 400, 100));
    const { values, guides } = movedPlacement(start, { x: 100, y: -40 }, SHIFT);
    expect(values).toMatchObject({ positionX: 300, positionY: 5 });
    expect(guides).toEqual([]);
  });

  it("cannot lose what it moves off the canvas", () => {
    // 16 pixels of the screen, 32 of the canvas, stay in sight.
    const { values } = movedPlacement(startOf(), { x: 5000, y: -5000 }, CTRL);
    expect(values).toMatchObject({ positionX: 200 + (1920 - 32 - 960), positionY: -(590 - 32) });
  });

  it("lines up and keeps in sight the place it rests at, whatever moves it there", () => {
    // Drawn 90 pixels right of its place, and half its size, by an animation.
    const { resting } = pictureAround(1, 1160, 540, 400, 100);
    const start = startOf({}, { ...pictureAround(1, 1250, 540, 200, 50), resting });
    const { values, guides } = movedPlacement(start, { x: -190, y: 100 }, NO_KEY);
    expect(values.positionX).toBe(0);
    expect(guides.map((guide) => guide.at)).toEqual([960]);
    expect(movedPlacement(start, { x: 5000, y: 0 }, CTRL).values.positionX).toBe(200 + (1920 - 32 - 960));
  });

  it("does not pull back one that was put out of sight with numbers", () => {
    const start = startOf({ positionX: 3000 }, pictureAround(1, 3960, 540, 400, 100));
    expect(movedPlacement(start, { x: 10, y: 0 }, CTRL).values.positionX).toBe(3000);
    expect(movedPlacement(start, { x: -10, y: 0 }, CTRL).values.positionX).toBe(2990);
  });
});

describe("resizing with a corner", () => {
  const corner = { x: 1360, y: 590 };

  it("follows the distance to the middle, proportions kept", () => {
    const outwards = { x: 1160 + 400, y: 540 + 100 };
    expect(resizedPlacement(startOf(), corner, outwards, NO_KEY).values).toEqual({
      positionX: 200,
      positionY: 0,
      scale: 2,
      rotation: 0,
    });
  });

  it("holds at the picture's own size, unless Ctrl is down", () => {
    const start = startOf({ scale: 0.5 });
    const almost = { x: 1160 + 402, y: 540 + 100.5 };
    expect(resizedPlacement(start, corner, almost, NO_KEY).values.scale).toBe(1);
    expect(resizedPlacement(start, corner, almost, CTRL).values.scale).toBeCloseTo(1.005, 5);
  });

  it("stays within the sizes the inspector takes", () => {
    expect(resizedPlacement(startOf(), corner, { x: 1160, y: 540 }, CTRL).values.scale).toBe(0.01);
    expect(resizedPlacement(startOf(), corner, { x: 90_000, y: 540 }, CTRL).values.scale).toBe(10);
  });
});

describe("turning with the round handle", () => {
  it("holds on the quarter turns, and Ctrl lets it pass", () => {
    expect(turnedPlacement(startOf(), 88, NO_KEY).values.rotation).toBe(90);
    expect(turnedPlacement(startOf({ rotation: 200 }), 67.5, NO_KEY).values.rotation).toBe(270);
    expect(turnedPlacement(startOf(), 88, CTRL).values.rotation).toBe(88);
    expect(turnedPlacement(startOf(), 80, NO_KEY).values.rotation).toBe(80);
  });

  it("goes by steps of 15 degrees with Shift", () => {
    expect(turnedPlacement(startOf(), 50, SHIFT).values.rotation).toBe(45);
    expect(turnedPlacement(startOf({ rotation: 10 }), 50, SHIFT).values.rotation).toBe(60);
  });

  it("stays within the turns the inspector takes", () => {
    expect(turnedPlacement(startOf({ rotation: 350 }), 20, CTRL).values.rotation).toBe(10);
    expect(turnedPlacement(startOf({ rotation: -350 }), -20, CTRL).values.rotation).toBe(-10);
    expect(turnedPlacement(startOf({ rotation: 340 }), 20, CTRL).values.rotation).toBe(360);
  });

  it("measures the turn around the middle, over the left side too", () => {
    const start = startOf();
    expect(turnAround(start, { x: 1160, y: 440 }, { x: 1260, y: 540 })).toBeCloseTo(90);
    expect(turnAround(start, { x: 1060, y: 550 }, { x: 1060, y: 530 })).toBeCloseTo(11.42, 1);
  });
});

describe("what the mouse holds", () => {
  const video = pictureAround(1, 960, 540, 1920, 1080);
  const overlay = pictureAround(2, 960, 540, 800, 450);
  const title = pictureAround(3, 960, 540, 400, 100, 30);
  const elements = [title, overlay, video];
  const middle = { x: 960, y: 540 };

  it("is the top element under it: a title over an overlay over the video", () => {
    expect(topElementAt(elements, middle, 0)?.clipId).toBe(3);
    expect(topElementAt(elements, { x: 960, y: 740 }, 0)?.clipId).toBe(2);
    expect(topElementAt(elements, { x: 20, y: 20 }, 0)?.clipId).toBe(1);
    expect(topElementAt([title, overlay], { x: 20, y: 20 }, 4)).toBeNull();
  });

  it("follows the turn of an element", () => {
    // On the title's own line, turned by 30 degrees, and where it would be without the turn.
    expect(topElementAt(elements, { x: 960 + 150, y: 540 + 87 }, 0)?.clipId).toBe(3);
    expect(topElementAt(elements, { x: 960 + 190, y: 540 }, 0)?.clipId).toBe(2);
  });

  it("finds a mirrored element where it is drawn", () => {
    const resting = { left: 400, top: 200, right: 700, bottom: 300 };
    const mirrored: PlacedPicture = { clipId: 4, matrix: [-1, 0, 0, 1, 700, 200], width: 300, height: 100, resting };
    expect(topElementAt([mirrored, video], { x: 450, y: 250 }, 0)?.clipId).toBe(4);
    expect(topElementAt([mirrored, video], { x: 750, y: 250 }, 0)?.clipId).toBe(1);
  });

  it("takes a title off the chosen video under it, not a title from under a frame over everything", () => {
    expect(elementHeldAt(elements, 1, middle, 0)?.clipId).toBe(3);
    const frame = pictureAround(5, 960, 540, 1920, 1080);
    expect(elementHeldAt([frame, title, video], 3, middle, 0)?.clipId).toBe(3);
    expect(elementHeldAt([frame, title, video], null, middle, 0)?.clipId).toBe(5);
  });

  it("knows the video behind everything, black bands or not", () => {
    const canvas = { width: 1920, height: 1080 };
    expect(reachesAcross(video.resting, canvas)).toBe(true);
    expect(reachesAcross(pictureAround(1, 960, 540, 607.5, 1080).resting, canvas)).toBe(true);
    expect(reachesAcross(pictureAround(1, 960, 540, 1919.4, 500).resting, canvas)).toBe(true);
    expect(reachesAcross(overlay.resting, canvas)).toBe(false);
    // As wide as the canvas, but moved aside.
    expect(reachesAcross(pictureAround(1, 1200, 540, 1920, 500).resting, canvas)).toBe(false);
  });

  it("is the chosen one while the pointer is on it, another beside it", () => {
    expect(elementHeldAt(elements, 2, { x: 960, y: 740 }, 0)?.clipId).toBe(2);
    expect(elementHeldAt(elements, 2, { x: 20, y: 20 }, 0)?.clipId).toBe(1);
  });
});
