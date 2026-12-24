import { describe, expect, it } from "vitest";

import { LARGEST_ZOOM, nextZoomStep, pictureTransform, shownPart, zoomAfterPinch, type PreviewZoom } from "./previewZoom";

/** An upright 1080 × 1920 canvas in a 400 × 480 preview: a quarter of its size, with bars on its sides. */
const CANVAS = { width: 1080, height: 1920 };
const AREA = { width: 400, height: 480 };

/** Where canvas point (`x`, `y`) is in the preview, in CSS pixels. */
function placeOf(zoom: PreviewZoom | null, x: number, y: number): { x: number; y: number } {
  const part = shownPart(zoom, AREA, CANVAS);
  return { x: ((x - part.left) / part.width) * AREA.width, y: ((y - part.top) / part.height) * AREA.height };
}

function pinch(x: number, y: number, distance: number) {
  return { middle: { x, y }, distance };
}

describe("the preview zoomed with two fingers", () => {
  it("shows the whole picture in the middle at first", () => {
    expect(placeOf(null, 0, 0)).toEqual({ x: 65, y: 0 });
    expect(placeOf(null, 1080, 1920)).toEqual({ x: 335, y: 480 });
    expect(pictureTransform(null, AREA, CANVAS)).toBeNull();
  });

  it("keeps what is between the fingers between them", () => {
    // The canvas's point (540, 480) is under (200, 120).
    const zoom = zoomAfterPinch(null, AREA, CANVAS, pinch(200, 120, 80), pinch(210, 140, 240));
    expect(zoom?.scale).toBe(3);
    const place = placeOf(zoom, 540, 480);
    expect(place.x).toBeCloseTo(210);
    expect(place.y).toBeCloseTo(140);
  });

  it("goes on from the last zoom, and moves without zooming", () => {
    const zoom = zoomAfterPinch(null, AREA, CANVAS, pinch(200, 240, 50), pinch(200, 240, 200));
    const moved = zoomAfterPinch(zoom, AREA, CANVAS, pinch(200, 240, 100), pinch(170, 300, 100));
    expect(moved?.scale).toBe(4);
    expect(moved?.centre).toEqual({ x: 570, y: 900 });
  });

  it("never leaves the picture, nor goes too close", () => {
    const corner = zoomAfterPinch(null, AREA, CANVAS, pinch(66, 1, 10), pinch(390, 470, 1000));
    expect(corner?.scale).toBe(LARGEST_ZOOM);
    expect(placeOf(corner, 0, 0)).toEqual({ x: 0, y: 0 });
  });

  it("keeps a side with bars centred", () => {
    // At 1.2 times, the picture is 324 CSS pixels wide in 400.
    const zoom = zoomAfterPinch(null, AREA, CANVAS, pinch(100, 240, 100), pinch(300, 240, 120));
    expect(zoom?.centre.x).toBe(540);
  });

  it("is the whole picture again when pinched back", () => {
    const zoom = zoomAfterPinch(null, AREA, CANVAS, pinch(200, 240, 50), pinch(200, 240, 200));
    expect(zoomAfterPinch(zoom, AREA, CANVAS, pinch(200, 240, 200), pinch(200, 240, 50))).toBeNull();
  });

  it("puts the picture where the box's layer says it is", () => {
    const zoom: PreviewZoom = { scale: 4, centre: { x: 570, y: 900 } };
    // The fitted picture's own point (400, 700), moved by the transform from the area's middle.
    const [, x, y, scale] = /translate\((.*)px, (.*)px\) scale\((.*)\)/.exec(pictureTransform(zoom, AREA, CANVAS) ?? "") ?? [];
    const fitted = placeOf(null, 400, 700);
    const drawn = {
      x: 200 + (fitted.x - 200) * Number(scale) + Number(x),
      y: 240 + (fitted.y - 240) * Number(scale) + Number(y),
    };
    expect(drawn.x).toBeCloseTo(placeOf(zoom, 400, 700).x);
    expect(drawn.y).toBeCloseTo(placeOf(zoom, 400, 700).y);
  });
});

describe("the zoom button", () => {
  it("goes closer on the box, then back to the whole picture", () => {
    const box = { x: 600, y: 700 };
    const closer = nextZoomStep(null, AREA, CANVAS, box);
    expect(closer).toEqual({ scale: 2, centre: { x: 600, y: 700 } });
    const closest = nextZoomStep(closer, AREA, CANVAS, box);
    expect(closest?.scale).toBe(4);
    expect(nextZoomStep(closest, AREA, CANVAS, box)).toBeNull();
    expect(nextZoomStep({ scale: 2.6, centre: box }, AREA, CANVAS, box)?.scale).toBe(4);
  });
});
