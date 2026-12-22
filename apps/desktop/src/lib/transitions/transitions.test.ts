import { describe, expect, it } from "vitest";

import type { ClipTransitionsView, ClipView, ProjectView, TransitionView } from "../api/types";
import {
  TRANSITION_CATEGORIES,
  TRANSITION_KINDS,
  categoryOf,
  directionsFor,
  fittedEdgeTicks,
  longestTicksWithoutHolding,
  transitionAtEdge,
  transitionMarksOf,
} from "./transitions";

const SECOND = 705_600_000;

const FADE: TransitionView = { kind: "fade", direction: null, durationTicks: SECOND / 2 };
const SLIDE: TransitionView = { kind: "slide", direction: "left", durationTicks: SECOND };

function clip(id: number, transitions: Partial<ClipTransitionsView>, durationTicks = 4 * SECOND): ClipView {
  return {
    id,
    durationTicks,
    transitions: {
      canHaveTransitions: true,
      entry: null,
      exit: null,
      previousClipId: null,
      nextClipId: null,
      heldFrameTicks: 0,
      handleTicks: null,
      borrowedTicks: 0,
      longestTransitionTicks: { start: 0, end: 0 },
      ...transitions,
    },
  } as ClipView;
}

function viewOf(clips: ClipView[]): ProjectView {
  return { tracks: [{ clips }] } as ProjectView;
}

describe("transitions at clip edges", () => {
  it("shows the next clip's entry at the end of a clip at a cut", () => {
    const first = clip(1, { exit: FADE, nextClipId: 2 });
    const second = clip(2, { entry: SLIDE, previousClipId: 1 });
    const view = viewOf([first, second]);
    expect(transitionAtEdge(view, first, "end")).toEqual(SLIDE);
    expect(transitionAtEdge(view, second, "start")).toEqual(SLIDE);
    // With nothing after it, the clip's own exit.
    expect(transitionAtEdge(view, second, "end")).toBeNull();
    expect(transitionAtEdge(view, clip(3, { exit: FADE }), "end")).toEqual(FADE);
  });

  it("lists every kind once, in six categories", () => {
    expect(TRANSITION_CATEGORIES.map(({ category }) => category)).toEqual([
      "basic",
      "movement",
      "blur",
      "light",
      "shapes",
      "effects",
    ]);
    expect(TRANSITION_KINDS).toHaveLength(33);
    expect(new Set(TRANSITION_KINDS).size).toBe(33);
    expect(categoryOf("whipPan")).toBe("blur");
    expect(directionsFor("blinds")).toEqual(["horizontal", "vertical"]);
  });

  it("proposes no more than the handle, unless there is none", () => {
    const first = clip(1, { nextClipId: 2 });
    const withHandle = clip(2, { previousClipId: 1, handleTicks: SECOND });
    const view = viewOf([first, withHandle]);
    expect(longestTicksWithoutHolding(view, withHandle, "start")).toBe(SECOND);
    expect(longestTicksWithoutHolding(view, first, "end")).toBe(SECOND);
    // A free edge, and a photo before the cut.
    expect(longestTicksWithoutHolding(view, withHandle, "end")).toBeNull();
    expect(longestTicksWithoutHolding(view, first, "start")).toBeNull();
    // Nothing left: the last picture is held, as before.
    const withoutHandle = clip(2, { previousClipId: 1, handleTicks: 0 });
    expect(longestTicksWithoutHolding(viewOf([first, withoutHandle]), withoutHandle, "start")).toBeNull();
  });

  it("offers directions only for the kinds that have some", () => {
    expect(directionsFor("fade")).toEqual([]);
    expect(directionsFor("slide")[0]).toBe("left");
    expect(directionsFor("zoom")).toEqual(["in", "out"]);
  });

  it("shortens marks that do not fit, like the engine", () => {
    expect(fittedEdgeTicks(3, 1, 8)).toEqual([3, 1]);
    expect(fittedEdgeTicks(3, 1, 2)).toEqual([1.5, 0.5]);
    const marks = transitionMarksOf(clip(1, { entry: SLIDE, exit: FADE }, 2 * SECOND), 100 / SECOND);
    expect(marks).toEqual([
      { edge: "start", transition: SLIDE, left: 0, width: 100 },
      { edge: "end", transition: FADE, left: 150, width: 50 },
    ]);
  });
});
