import { describe, expect, it, vi } from "vitest";

import { PlaceGesture, type PlaceStart } from "./placeGesture.svelte";

/** A 200 × 100 title 100 pixels right of the middle of a 1000 × 2000 canvas, shown at half its size. */
const START: PlaceStart = {
  picture: { clipId: 7, matrix: [1, 0, 0, 1, 500, 750], width: 200, height: 100 },
  values: { positionX: 100, positionY: -200, scale: 1.5, rotation: 0 },
  canvas: { width: 1000, height: 2000 },
  screenScale: 0.5,
};

function begun(byHandle = false): { gesture: PlaceGesture; tick: ReturnType<typeof vi.fn> } {
  const tick = vi.fn();
  const gesture = new PlaceGesture(tick);
  gesture.begin(START, 1, { x: 600, y: 800 }, { x: 300, y: 400 }, byHandle);
  return { gesture, tick };
}

/** Moves finger `pointerId` to a canvas point, seen where the screen shows it. */
function moveTo(gesture: PlaceGesture, pointerId: number, x: number, y: number): void {
  gesture.move(pointerId, { x, y }, { x: x / 2, y: y / 2 });
}

describe("placing a picture with fingers", () => {
  it("taps when the finger stays", () => {
    const { gesture } = begun();
    moveTo(gesture, 1, 606, 800);
    expect(gesture.matrix).toBeNull();
    expect(gesture.lift(1)).toEqual({ type: "tapped" });
  });

  it("lands on the middle with one tick, and leaves it when the finger goes on", () => {
    const { gesture, tick } = begun();
    moveTo(gesture, 1, 508, 830);
    expect(gesture.guides).toEqual([{ direction: "upright", at: 500, from: 0, to: 2000 }]);
    moveTo(gesture, 1, 504, 830);
    expect(tick).toHaveBeenCalledTimes(1);
    moveTo(gesture, 1, 460, 830);
    expect(gesture.guides).toEqual([]);
    expect(gesture.lift(1)).toMatchObject({ type: "placed", clipId: 7, after: { positionX: -40, positionY: -170 } });
  });

  it("sends the exact middle", () => {
    const { gesture } = begun();
    moveTo(gesture, 1, 508, 830);
    expect(gesture.lift(1)).toMatchObject({ after: { positionX: 0 } });
  });

  it("lines up with what else shows", () => {
    const { gesture } = begun();
    gesture.neighbours = [{ left: 640, top: 100, right: 900, bottom: 200 }];
    moveTo(gesture, 1, 734, 830);
    expect(gesture.guides).toEqual([{ direction: "upright", at: 640, from: 100, to: 880 }]);
  });

  it("turns and resizes around the middle from the corner handle", () => {
    const { gesture, tick } = begun(true);
    // From right of the middle to twice as far under it: a quarter turn and twice the size.
    gesture.lift(1);
    gesture.begin(START, 1, { x: 700, y: 800 }, { x: 350, y: 400 }, true);
    moveTo(gesture, 1, 600, 1000);
    expect(tick).toHaveBeenCalledTimes(1);
    expect(gesture.lift(1)).toMatchObject({ after: { positionX: 100, positionY: -200, scale: 3, rotation: 90 } });
  });

  it("goes on with the finger that stays, and keeps the box until the edit is answered", () => {
    const { gesture } = begun();
    gesture.addFinger(2, { x: 700, y: 800 });
    moveTo(gesture, 2, 800, 800);
    expect(gesture.lift(1)).toBeNull();
    moveTo(gesture, 2, 800, 900);
    expect(gesture.lift(2)).toMatchObject({ after: { scale: 3 } });
    expect(gesture.matrix).not.toBeNull();
    gesture.settle();
    expect(gesture.matrix).toBeNull();
  });
});
