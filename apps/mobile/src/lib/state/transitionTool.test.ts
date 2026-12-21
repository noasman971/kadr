// The mobile transition tool (phase 9o, decision record 0151), with a
// stand-in editor: which edge the sheet shows, what each change sends and for
// which clip and project, and where the preview goes.

import { describe, expect, it } from "vitest";

import type { ClipView, EditRequest, ProjectView, TransitionView } from "$desktop/api/types";
import { TICKS_PER_SECOND, ticksPerFrame } from "$desktop/time/ticks";

import { TransitionTool } from "./transitionTool.svelte";

const SECOND = TICKS_PER_SECOND;
const FRAME = ticksPerFrame({ numerator: 30, denominator: 1 });
const FADE: TransitionView = { kind: "fade", direction: null, durationTicks: SECOND };

/** Clips 1 (0–3 s), 2 (3–6 s) and 3 (6–9 s) touching on track 1; the cut at 3 s fades when `withFade`. */
function projectView(openingIdentity = 7, withFade = false): ProjectView {
  const clip = (id: number, start: number, entry: TransitionView | null): ClipView =>
    ({
      id,
      trackId: 1,
      kind: "video",
      name: `clip ${id}`,
      startTicks: start * SECOND,
      durationTicks: 3 * SECOND,
      transitions: {
        canHaveTransitions: true,
        entry,
        exit: null,
        previousClipId: id > 1 ? id - 1 : null,
        nextClipId: id < 3 ? id + 1 : null,
        heldFrameTicks: 0,
      },
    }) as unknown as ClipView;
  return {
    openingIdentity,
    revision: 1,
    settings: { canvasWidth: 1080, canvasHeight: 1920, frameRateNumerator: 30, frameRateDenominator: 1 },
    durationTicks: 9 * SECOND,
    tracks: [{ id: 1, kind: "video", clips: [clip(1, 0, null), clip(2, 3, withFade ? FADE : null), clip(3, 6, null)] }],
  } as unknown as ProjectView;
}

function standInEditor() {
  const editor = {
    view: projectView() as ProjectView | null,
    notice: null as string | null,
    playheadTicks: 0,
    sent: [] as Array<{ request: EditRequest; openingIdentity: number | null }>,
    seek(ticks: number) {
      editor.playheadTicks = ticks;
    },
    pause() {},
    async edit(request: EditRequest, openingIdentity: number | null) {
      editor.sent.push({ request, openingIdentity });
      // The back end puts a fade at the cut.
      if (request.type === "setEdgeTransition") {
        editor.view = projectView(7, true);
      }
      return [];
    },
  };
  return editor;
}

describe("the transition sheet", () => {
  it("opens on a cut, showing the entry of the clip after it", () => {
    const editor = standInEditor();
    editor.view = projectView(7, true);
    const tool = new TransitionTool(editor);
    tool.openAtCut(1);

    expect(tool.target).toEqual({ clipId: 1, edge: "end" });
    expect(tool.transition).toEqual(FADE);
    expect(tool.clipWithEntry?.id).toBe(2);
    // Halfway through the fade, on a frame's start.
    expect(editor.playheadTicks).toBe(3 * SECOND + SECOND / 2 - ((SECOND / 2) % FRAME));
  });

  it("opens from the tools on the cut after the clip, or its start for the last one", () => {
    const editor = standInEditor();
    const tool = new TransitionTool(editor);
    tool.openForClip(2);
    expect(tool.target).toEqual({ clipId: 2, edge: "end" });
    tool.openForClip(3);
    expect(tool.target).toEqual({ clipId: 3, edge: "start" });
    tool.chooseEdge("end");
    expect(tool.target).toEqual({ clipId: 3, edge: "end" });
    expect(tool.clipWithEntry).toBeNull();
  });

  it("sends each change for the sheet's clip and project", async () => {
    const editor = standInEditor();
    const tool = new TransitionTool(editor);
    tool.openAtCut(1);
    await tool.chooseKind("slide");
    await tool.setDirection("up");
    await tool.setDuration(0.8);
    await tool.chooseKind("none");

    expect(editor.sent).toEqual([
      { request: { type: "setEdgeTransition", clipId: 1, edge: "end", changes: { kind: "slide" } }, openingIdentity: 7 },
      { request: { type: "setEdgeTransition", clipId: 1, edge: "end", changes: { direction: "up" } }, openingIdentity: 7 },
      {
        request: { type: "setEdgeTransition", clipId: 1, edge: "end", changes: { durationTicks: Math.round(0.8 * SECOND) } },
        openingIdentity: 7,
      },
      { request: { type: "removeEdgeTransition", clipId: 1, edge: "end" }, openingIdentity: 7 },
    ]);
  });

  it("puts its transition at every cut of the clip's track, and says how many", async () => {
    const editor = standInEditor();
    editor.view = projectView(7, true);
    const tool = new TransitionTool(editor);
    tool.openAtCut(1);
    await tool.applyToEveryCut();

    expect(editor.sent).toEqual([
      {
        request: {
          type: "applyTransitionToCuts",
          source: { type: "edge", clipId: 1, edge: "end" },
          scope: { type: "track", trackId: 1 },
        },
        openingIdentity: 7,
      },
    ]);
    expect(editor.notice).toContain("2");
  });

  it("sends nothing to a project opened meanwhile, and closes", async () => {
    const editor = standInEditor();
    const tool = new TransitionTool(editor);
    tool.openAtCut(1);
    editor.view = projectView(8);
    await tool.chooseKind("fade");
    tool.viewChanged();

    expect(editor.sent).toEqual([]);
    expect(tool.target).toBeNull();
  });
});
