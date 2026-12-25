// The clock of the transition tiles, with a stand-in for the page's frames.

import { describe, expect, it } from "vitest";

import { TileClock, loopMomentAt, type LoopMoment } from "./tileClock";

function standInPage() {
  const page = {
    asked: null as ((now: number) => void) | null,
    requestFrame(callback: (now: number) => void) {
      page.asked = callback;
      return 1;
    },
    cancelFrame() {
      page.asked = null;
    },
    /** Shows `count` frames of a 60 Hz screen. */
    show(count: number, from = 0) {
      for (let index = 0; index < count; index += 1) {
        const asked = page.asked;
        page.asked = null;
        asked?.(from + (index * 1000) / 60);
      }
    },
  };
  return page;
}

describe("the tiles' clock", () => {
  it("draws every tile at the same moment, 24 times a second at most", () => {
    const page = standInPage();
    const clock = new TileClock(page);
    const drawn: LoopMoment[][] = [[], []];
    clock.add((moment) => drawn[0]?.push(moment));
    clock.add((moment) => drawn[1]?.push(moment));
    page.show(60);

    expect(drawn[0]?.length).toBeGreaterThanOrEqual(18);
    expect(drawn[0]?.length).toBeLessThanOrEqual(24);
    expect(drawn[1]).toEqual(drawn[0]);
  });

  it("asks for nothing without a tile", () => {
    const page = standInPage();
    const clock = new TileClock(page);
    expect(page.asked).toBeNull();
    const removeFirst = clock.add(() => undefined);
    const removeSecond = clock.add(() => undefined);
    removeFirst();
    expect(page.asked).not.toBeNull();
    removeSecond();
    expect(page.asked).toBeNull();
  });

  it("rests on each picture, then goes back to the first", () => {
    expect(loopMomentAt(0)).toEqual({ progress: 0, isReturning: false });
    expect(loopMomentAt(825).progress).toBeCloseTo(0.5);
    expect(loopMomentAt(1600)).toEqual({ progress: 1, isReturning: false });
    expect(loopMomentAt(1650)).toEqual({ progress: 0, isReturning: true });
    expect(loopMomentAt(3300)).toEqual({ progress: 0, isReturning: false });
  });
});
