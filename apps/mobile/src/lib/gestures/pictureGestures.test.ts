import { describe, expect, it } from "vitest";

import type { ClipView } from "$desktop/api/types";
import { applyMatrix, type AffineMatrix } from "$desktop/blur/sourceMapping";

import {
  LARGEST_PINCHED_SCALE,
  changedValues,
  isOnPicture,
  matrixAfterChange,
  pictureCentre,
  pictureValuesAt,
  snappedRotation,
  valuesAfterKey,
  valuesAfterMove,
  valuesAfterPinch,
  type PictureValues,
} from "./pictureGestures";

const AT_REST: PictureValues = { positionX: 0, positionY: 0, scale: 1, rotation: 0 };
/** A 200 × 100 picture centred on a 1920 × 1080 canvas. */
const CENTRED: AffineMatrix = [1, 0, 0, 1, 860, 490];

function closeTo(found: { x: number; y: number }, expected: { x: number; y: number }): void {
  expect(found.x).toBeCloseTo(expected.x, 6);
  expect(found.y).toBeCloseTo(expected.y, 6);
}

describe("a picture's values", () => {
  it("are read where the playhead is, animated ones included", () => {
    const clip = {
      startTicks: 1000,
      durationTicks: 1000,
      positionX: { value: 5, keyframes: [] },
      positionY: {
        value: 0,
        keyframes: [
          { offsetTicks: 0, value: 0, curve: { type: "linear" } },
          { offsetTicks: 1000, value: 100, curve: { type: "linear" } },
        ],
      },
      scale: { value: 2, keyframes: [] },
      rotation: { value: 0, keyframes: [] },
    } as unknown as ClipView;
    expect(pictureValuesAt(clip, 1500)).toEqual({ positionX: 5, positionY: 50, scale: 2, rotation: 0 });
    expect(pictureValuesAt(clip, 0).positionY).toBe(0);
  });
});

describe("one finger", () => {
  it("moves the picture's centre with it, kept on the canvas", () => {
    expect(valuesAfterMove(AT_REST, { x: 30, y: -40 }, 1920, 1080)).toEqual({ ...AT_REST, positionX: 30, positionY: -40 });
    expect(valuesAfterMove(AT_REST, { x: 5000, y: -5000 }, 1920, 1080)).toEqual({
      ...AT_REST,
      positionX: 960,
      positionY: -540,
    });
  });
});

describe("two fingers", () => {
  it("pinch the picture larger or smaller, within bounds", () => {
    const pinched = valuesAfterPinch(AT_REST, [{ x: 0, y: 0 }, { x: 100, y: 0 }], [{ x: 0, y: 0 }, { x: 250, y: 0 }], false);
    expect(pinched).toEqual({ ...AT_REST, scale: 2.5 });
    const huge = valuesAfterPinch(AT_REST, [{ x: 0, y: 0 }, { x: 1, y: 0 }], [{ x: 0, y: 0 }, { x: 900, y: 0 }], false);
    expect(huge.scale).toBe(LARGEST_PINCHED_SCALE);
  });

  it("turn it only when asked, clockwise as the screen goes down", () => {
    const fingers: [{ x: number; y: number }, { x: number; y: number }] = [{ x: 0, y: 0 }, { x: 100, y: 0 }];
    const turned: [{ x: number; y: number }, { x: number; y: number }] = [{ x: 0, y: 0 }, { x: 0, y: 100 }];
    expect(valuesAfterPinch(AT_REST, fingers, turned, true).rotation).toBeCloseTo(90, 6);
    expect(valuesAfterPinch(AT_REST, fingers, turned, false).rotation).toBe(0);
  });

  it("land on upright when they turn it only a little", () => {
    const fingers: [{ x: number; y: number }, { x: number; y: number }] = [{ x: 0, y: 0 }, { x: 100, y: 0 }];
    const slightly: [{ x: number; y: number }, { x: number; y: number }] = [{ x: 0, y: 0 }, { x: 100, y: 5 }];
    expect(valuesAfterPinch(AT_REST, fingers, slightly, true).rotation).toBe(0);
    expect(snappedRotation(93)).toBe(90);
    expect(snappedRotation(-178)).toBe(-180);
    expect(snappedRotation(30)).toBe(30);
  });

  it("turn the short way when the line between them crosses the left", () => {
    // From 170° to −170°: twenty degrees clockwise, not 340 the other way.
    const fingers: [{ x: number; y: number }, { x: number; y: number }] = [{ x: 0, y: 0 }, { x: -100, y: 17.632698 }];
    const crossed: [{ x: number; y: number }, { x: number; y: number }] = [{ x: 0, y: 0 }, { x: -100, y: -17.632698 }];
    expect(valuesAfterPinch(AT_REST, fingers, crossed, true).rotation).toBeCloseTo(20, 3);
  });
});

describe("an arrow key", () => {
  it("turns right and left, close to upright too", () => {
    expect(valuesAfterKey(AT_REST, "ArrowRight")).toEqual({ ...AT_REST, rotation: 5 });
    expect(valuesAfterKey(AT_REST, "ArrowLeft")).toEqual({ ...AT_REST, rotation: -5 });
  });

  it("resizes up and down, within bounds", () => {
    const larger = valuesAfterKey(AT_REST, "ArrowUp");
    expect(larger?.scale).toBeCloseTo(1.05, 6);
    expect(larger && valuesAfterKey(larger, "ArrowDown")?.scale).toBeCloseTo(1, 6);
    const largest = { ...AT_REST, scale: LARGEST_PINCHED_SCALE };
    expect(valuesAfterKey(largest, "ArrowUp")).toEqual(largest);
  });

  it("is the only key that changes anything", () => {
    expect(valuesAfterKey(AT_REST, "Enter")).toBeNull();
  });
});

describe("what is sent", () => {
  it("names only the values that changed, rounded to what a finger means", () => {
    expect(changedValues(AT_REST, { ...AT_REST, positionX: 12.345, scale: 1.23456 })).toEqual([
      { value: "positionX", amount: 12.3 },
      { value: "scale", amount: 1.235 },
    ]);
    expect(changedValues(AT_REST, { ...AT_REST, rotation: 0.0001 })).toEqual([]);
  });
});

describe("the box while fingers move", () => {
  it("follows a move", () => {
    const matrix = matrixAfterChange(CENTRED, { x: 960, y: 540 }, AT_REST, { ...AT_REST, positionX: 100, positionY: 20 });
    closeTo(applyMatrix(matrix, { x: 0, y: 0 }), { x: 960, y: 510 });
  });

  it("grows and turns around its centre", () => {
    const centre = pictureCentre(CENTRED, 200, 100);
    closeTo(centre, { x: 960, y: 540 });
    const doubled = matrixAfterChange(CENTRED, centre, AT_REST, { ...AT_REST, scale: 2 });
    closeTo(applyMatrix(doubled, { x: 0, y: 0 }), { x: 760, y: 440 });
    closeTo(applyMatrix(doubled, { x: 200, y: 100 }), { x: 1160, y: 640 });
    const turned = matrixAfterChange(CENTRED, centre, AT_REST, { ...AT_REST, rotation: 90 });
    // The top-left corner goes to the top right once turned a quarter clockwise.
    closeTo(applyMatrix(turned, { x: 0, y: 0 }), { x: 1010, y: 440 });
  });

  it("knows whether a finger is on the picture", () => {
    expect(isOnPicture(CENTRED, 200, 100, { x: 960, y: 540 }, 0)).toBe(true);
    expect(isOnPicture(CENTRED, 200, 100, { x: 850, y: 540 }, 0)).toBe(false);
    expect(isOnPicture(CENTRED, 200, 100, { x: 850, y: 540 }, 20)).toBe(true);
  });
});
