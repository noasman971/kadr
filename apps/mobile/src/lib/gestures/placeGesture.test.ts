import { describe, expect, it, vi } from "vitest";

import { PlaceGesture, type Placed, type PlaceStart } from "./placeGesture.svelte";

/** A 200 × 100 title 100 pixels right of the middle of a 1000 × 2000 canvas, shown at half its size. */
const START: PlaceStart = {
  picture: {
    clipId: 7,
    matrix: [1, 0, 0, 1, 500, 750],
    width: 200,
    height: 100,
    resting: { left: 500, top: 750, right: 700, bottom: 850 },
  },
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

/** Lifts the last finger, which must have moved the picture. */
function placedBy(gesture: PlaceGesture, pointerId: number): Placed {
  const result = gesture.lift(pointerId);
  if (result?.type !== "placed") {
    throw new Error("the picture did not move");
  }
  return result;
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

  it("holds on the middle until the finger is clearly further, on that axis only", () => {
    const { gesture } = begun();
    moveTo(gesture, 1, 508, 830);
    // 12 CSS pixels away: further than what takes it, not than what holds it.
    expect(gesture.move(1, { x: 476, y: 846 }, { x: 238, y: 423 })?.after).toMatchObject({ positionX: 0, positionY: -154 });
    expect(gesture.move(1, { x: 472, y: 846 }, { x: 236, y: 423 })?.after.positionX).toBe(-28);
    expect(gesture.move(1, { x: 476, y: 846 }, { x: 238, y: 423 })?.after.positionX).toBe(-24);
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
    gesture.cancel();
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
    expect(gesture.isMoving).toBe(true);
    const placed = placedBy(gesture, 2);
    expect(placed).toMatchObject({ after: { scale: 3 } });
    expect(gesture.matrix).not.toBeNull();
    expect(gesture.isMoving).toBe(false);
    gesture.settle(placed);
    expect(gesture.matrix).toBeNull();
  });

  it("keeps the box on its middle when the title's words change under the finger", () => {
    const { gesture } = begun();
    const shorter = { ...START.picture, width: 120 };
    expect(gesture.matrixOf(shorter)).toEqual(START.picture.matrix);
    moveTo(gesture, 1, 460, 830);
    expect(gesture.matrixOf(START.picture)).toEqual([1, 0, 0, 1, 360, 780]);
    expect(gesture.matrixOf(shorter)).toEqual([1, 0, 0, 1, 400, 780]);
    gesture.lift(1);
    expect(gesture.matrixOf(shorter)).toEqual([1, 0, 0, 1, 400, 780]);
  });

  it("does nothing when the corner handle is tapped", () => {
    const { gesture } = begun(true);
    moveTo(gesture, 1, 606, 800);
    expect(gesture.lift(1)).toBeNull();
    expect(gesture.isHeld).toBe(false);
  });

  it("puts the picture back when the finger is taken away", () => {
    const { gesture } = begun();
    moveTo(gesture, 1, 460, 830);
    gesture.cancel();
    expect(gesture.isHeld).toBe(false);
    expect(gesture.matrix).toBeNull();
    expect(gesture.guides).toEqual([]);
    expect(gesture.lift(1)).toBeNull();
  });
});

describe("a gesture before the last one's edit is answered", () => {
  /** The picture dragged by (-140, +30), its edit on its way; its middle is at (460, 830). */
  function draggedOnce(): { gesture: PlaceGesture; first: Placed } {
    const { gesture } = begun();
    moveTo(gesture, 1, 460, 830);
    return { gesture, first: placedBy(gesture, 1) };
  }

  /** A finger takes the picture where the project's old view still says it is. */
  function takeAgain(gesture: PlaceGesture): void {
    gesture.begin(gesture.startFrom(START), 2, { x: 460, y: 830 }, { x: 230, y: 415 });
  }

  it("goes on from where the last one left the picture", () => {
    const { gesture, first } = draggedOnce();
    takeAgain(gesture);
    moveTo(gesture, 2, 400, 880);
    expect(gesture.matrix).toEqual([1, 0, 0, 1, 300, 830]);
    const second = placedBy(gesture, 2);
    expect(second).toMatchObject({ before: { positionX: -40, positionY: -170 }, after: { positionX: -100, positionY: -120 } });
    // The first answer does not take the box back to the first place.
    gesture.settle(first);
    expect(gesture.matrix).toEqual([1, 0, 0, 1, 300, 830]);
    gesture.settle(second);
    expect(gesture.matrix).toBeNull();
    expect(gesture.startFrom(START)).toBe(START);
  });

  it("leaves the box there after a tap or a finger taken away", () => {
    const { gesture } = draggedOnce();
    const left = gesture.matrix;
    takeAgain(gesture);
    expect(gesture.lift(2)).toEqual({ type: "tapped" });
    expect(gesture.matrix).toEqual(left);
    takeAgain(gesture);
    moveTo(gesture, 2, 400, 880);
    gesture.cancel();
    expect(gesture.matrix).toEqual(left);
  });

  it("starts from the project for another picture, or once the picture went away", () => {
    const { gesture } = draggedOnce();
    const other = { ...START, picture: { ...START.picture, clipId: 8 } };
    expect(gesture.startFrom(other)).toBe(other);
    gesture.forget();
    expect(gesture.startFrom(START)).toBe(START);
    expect(gesture.matrix).toBeNull();
  });

  it("adds up arrow keys pressed faster than they are answered", () => {
    const gesture = new PlaceGesture(vi.fn());
    for (let press = 0; press < 3; press += 1) {
      const start = gesture.startFrom(START);
      gesture.leaveAt(start, { ...start.values, rotation: start.values.rotation + 5 });
    }
    expect(gesture.startFrom(START).values.rotation).toBe(15);
  });
});
