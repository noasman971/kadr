// What the transition tiles draw, read at a few points of the tile: the
// leaving picture alone at 0, the arriving one alone at 1 for every kind and
// way, and each family of styles on its way.

import { describe, expect, it } from "vitest";

import type { TransitionDirection, TransitionKind } from "$desktop/api/types";
import { TRANSITION_KINDS, directionsFor } from "$desktop/transitions/transitions";

import { PointContext, namedPicture, type Shown } from "./pointContext";
import { drawTransition } from "./transitionDrawing";

const SIZE = 100;
const PAIR = { leaving: namedPicture("leaving", SIZE), arriving: namedPicture("arriving", SIZE) };
/** A grid over the tile, its edges included. */
const PLACES = [0.6, 12.3, 27.1, 41.7, 50.4, 63.9, 78.2, 90.1, 99.4];
const GRID = PLACES.flatMap((y) => PLACES.map((x): [number, number] => [x, y]));

const STYLES = TRANSITION_KINDS.flatMap((kind) => {
  const directions = directionsFor(kind);
  return directions.length > 0 ? directions.map((direction) => ({ kind, direction })) : [{ kind, direction: null }];
});

function drawn(
  style: { kind: TransitionKind; direction: TransitionDirection | null },
  progress: number,
  points = GRID,
): Shown[] {
  const context = new PointContext(points);
  drawTransition(context, style, progress, PAIR, SIZE);
  return context.read();
}

/** What shows at one point. */
function shownAt(kind: TransitionKind, direction: TransitionDirection | null, progress: number, x: number, y: number): Shown {
  const [shown] = drawn({ kind, direction }, progress, [[x, y]]);
  return shown ?? { leaving: 0, arriving: 0, other: 0 };
}

describe("the transition tiles", () => {
  it.each(STYLES)("$kind $direction shows only the first picture at 0, only the second at 1", (style) => {
    for (const shown of drawn(style, 0)) {
      expect(shown.leaving).toBeCloseTo(1, 5);
      expect(shown.arriving + shown.other).toBeCloseTo(0, 5);
    }
    for (const shown of drawn(style, 1)) {
      expect(shown.arriving).toBeCloseTo(1, 5);
      expect(shown.leaving + shown.other).toBeCloseTo(0, 5);
    }
  });

  it.each(STYLES)("$kind $direction starts and ends without a jump", (style) => {
    const mean = (all: Shown[], key: "leaving" | "arriving") => all.reduce((sum, shown) => sum + shown[key], 0) / all.length;
    expect(mean(drawn(style, 0.01), "leaving")).toBeGreaterThan(0.85);
    expect(mean(drawn(style, 0.99), "arriving")).toBeGreaterThan(0.85);
  });

  it.each(STYLES)("$kind $direction is on its way halfway through", (style) => {
    expect(drawn(style, 0.5).every((shown) => shown.leaving > 0.99)).toBe(false);
    expect(drawn(style, 0.35).every((shown) => shown.arriving > 0.99)).toBe(false);
  });

  it("wipes, slides and covers go the way they are told", () => {
    for (const kind of ["wipe", "slide", "cover"] as const) {
      // Going left, the arriving picture comes from the right.
      expect(shownAt(kind, "left", 0.5, 90, 50).arriving).toBeCloseTo(1, 5);
      expect(shownAt(kind, "left", 0.5, 10, 50).arriving).toBeCloseTo(0, 5);
      expect(shownAt(kind, "right", 0.5, 10, 50).arriving).toBeCloseTo(1, 5);
      expect(shownAt(kind, "down", 0.5, 50, 10).arriving).toBeCloseTo(1, 5);
      expect(shownAt(kind, "up", 0.5, 50, 10).arriving).toBeCloseTo(0, 5);
    }
  });

  it("a circle opens from the middle and closes onto it, a clock starts at noon", () => {
    expect(shownAt("circleOpen", null, 0.5, 50, 50).arriving).toBeCloseTo(1, 5);
    expect(shownAt("circleOpen", null, 0.5, 5, 5).leaving).toBeCloseTo(1, 5);
    expect(shownAt("circleClose", null, 0.5, 50, 50).leaving).toBeCloseTo(1, 5);
    expect(shownAt("circleClose", null, 0.5, 5, 5).arriving).toBeCloseTo(1, 5);
    expect(shownAt("clockWipe", null, 0.4, 60, 10).arriving).toBeCloseTo(1, 5);
    expect(shownAt("clockWipe", null, 0.4, 40, 10).leaving).toBeCloseTo(1, 5);
  });

  it("doors open on their middle, and a dip hides both pictures halfway", () => {
    expect(shownAt("splitDoors", "horizontal", 0.5, 50, 10).arriving).toBeGreaterThan(0.5);
    expect(shownAt("splitDoors", "horizontal", 0.5, 5, 50).leaving).toBeCloseTo(1, 5);
    expect(shownAt("splitDoors", "vertical", 0.5, 10, 50).arriving).toBeGreaterThan(0.5);
    expect(shownAt("dipToBlack", null, 0.5, 50, 50).other).toBeCloseTo(1, 5);
  });
});
