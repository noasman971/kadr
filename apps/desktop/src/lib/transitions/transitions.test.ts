import { describe, expect, it } from "vitest";

import type { ClipTransitionsView, ClipView, ProjectView, TransitionView } from "../api/types";
import { directionsFor, fittedEdgeTicks, transitionAtEdge, transitionMarksOf } from "./transitions";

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

  it("offers directions for slides and zooms only", () => {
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
