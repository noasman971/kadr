import { describe, expect, it } from "vitest";

import { cornerButtonPlaces, type BoxCorners } from "./cornerButtons";

/** A 1000 × 1000 canvas shown at half its size, in the preview's middle. */
const SCREEN = { scale: 0.5, left: 0, top: 50, width: 500, height: 600 };
/** How far a finger's target reaches around a button. */
const TARGET = 22;

/** A box of `width` × `height` canvas pixels in the middle of the canvas, turned by `degrees`. */
function box(width: number, height: number, degrees = 0): BoxCorners {
  const angle = (degrees * Math.PI) / 180;
  return [
    [-1, -1],
    [1, -1],
    [1, 1],
    [-1, 1],
  ].map(([x = 0, y = 0]) => ({
    x: 500 + ((x * width) / 2) * Math.cos(angle) - ((y * height) / 2) * Math.sin(angle),
    y: 500 + ((x * width) / 2) * Math.sin(angle) + ((y * height) / 2) * Math.cos(angle),
  })) as BoxCorners;
}

describe("the buttons around a title", () => {
  it("stand a little outside a large box's corners", () => {
    const [topLeft, , bottomRight] = cornerButtonPlaces(box(600, 800), SCREEN);
    expect(topLeft.x).toBeCloseTo(100 - 4.8);
    expect(topLeft.y).toBeCloseTo(100 - 6.4);
    expect(bottomRight.x).toBeCloseTo(400 + 4.8);
    expect(bottomRight.y).toBeCloseTo(500 + 6.4);
  });

  it("leave the middle of a small title to the finger that moves it", () => {
    for (const degrees of [0, 30, 90, 200]) {
      for (const place of cornerButtonPlaces(box(70, 60, degrees), SCREEN)) {
        expect(Math.hypot(place.x - 250, place.y - 300)).toBeGreaterThan(TARGET * 2);
      }
    }
    const [topLeft, topRight] = cornerButtonPlaces(box(70, 60), SCREEN);
    expect(topRight.x - topLeft.x).toBeCloseTo(4 * TARGET);
  });

  it("stay whole inside the preview", () => {
    const [topLeft, , bottomRight] = cornerButtonPlaces(box(2000, 2000), SCREEN);
    expect(topLeft).toEqual({ x: 14, y: 14 });
    expect(bottomRight).toEqual({ x: 486, y: 586 });
  });
});
