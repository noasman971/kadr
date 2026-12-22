// The mobile transition tool (decision records 0151 and 0154), with a stand-in
// editor: which edge the sheet shows, what each change sends and for which clip
// and project, how long a transition may last, and what the preview plays.

import { describe, expect, it } from "vitest";

import type { ClipView, EditNotice, EditRequest, ProjectView, TransitionView } from "$desktop/api/types";
import { TICKS_PER_SECOND, ticksPerFrame } from "$desktop/time/ticks";

import { TransitionTool } from "./transitionTool.svelte";
import { translate } from "../i18n/translate";

const SECOND = TICKS_PER_SECOND;
const FRAME = ticksPerFrame({ numerator: 30, denominator: 1 });
const FADE: TransitionView = { kind: "fade", direction: null, durationTicks: SECOND };
/** Halfway through the fade at the first cut, on a frame's start. */
const MIDDLE_OF_FADE = 3 * SECOND + SECOND / 2 - ((SECOND / 2) % FRAME);

/** Clips 1 (0–3 s), 2 (3–6 s) and 3 (6–9 s) touching on track 1; the cut at 3 s fades when `withFade`. */
function projectView(openingIdentity = 7, withFade = false, longest = 2 * SECOND): ProjectView {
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
        handleTicks: null,
        borrowedTicks: 0,
        longestTransitionTicks: { start: longest, end: longest },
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
    /** What the next edits answer; `null` refuses them. */
    notices: [] as EditNotice[] | null,
    played: [] as Array<[number, number]>,
    /** Ends the last stretch played: at its end, or stopped. */
    endPlaying: null as ((isPlayed: boolean) => void) | null,
    seek(ticks: number) {
      editor.playheadTicks = ticks;
    },
    pause() {
      editor.endPlaying?.(false);
    },
    async editForNotices(request: EditRequest, openingIdentity: number | null) {
      editor.sent.push({ request, openingIdentity });
      if (editor.notices && request.type === "setTransitionAtCut") {
        editor.view = projectView(7, true);
      } else if (editor.notices && request.type === "removeTransitionAtCut") {
        editor.view = projectView();
      }
      return editor.notices;
    },
    playStretch(startTicks: number, endTicks: number) {
      editor.played.push([startTicks, endTicks]);
      return new Promise<boolean>((resolve) => (editor.endPlaying = resolve));
    },
  };
  return editor;
}

/** Lets the answers already given be heard. */
const settle = () => new Promise((resolve) => setTimeout(resolve));

describe("the transition sheet", () => {
  it("opens on a cut, showing the entry of the clip after it", () => {
    const editor = standInEditor();
    editor.view = projectView(7, true);
    const tool = new TransitionTool(editor);
    tool.openAtCut(1);

    expect(tool.target).toEqual({ clipId: 1, edge: "end" });
    expect(tool.offersEdges).toBe(false);
    expect(tool.transition).toEqual(FADE);
    expect(editor.playheadTicks).toBe(MIDDLE_OF_FADE);
  });

  it("opens from the tools on the cut after the clip, or its start for the last one", () => {
    const tool = new TransitionTool(standInEditor());
    tool.openForClip(2);
    expect(tool.target).toEqual({ clipId: 2, edge: "end" });
    expect(tool.offersEdges).toBe(true);
    tool.openForClip(3);
    expect(tool.target).toEqual({ clipId: 3, edge: "start" });
    tool.chooseEdge("end");
    expect(tool.target).toEqual({ clipId: 3, edge: "end" });
  });

  it("sends each change for the sheet's clip and project", async () => {
    const editor = standInEditor();
    const tool = new TransitionTool(editor);
    tool.openAtCut(1);
    void tool.chooseKind("slide");
    await settle();
    void tool.setDirection("up");
    await settle();
    void tool.setDuration(0.8 * SECOND);
    await settle();
    await tool.chooseKind("none");

    const edge = { clipId: 1, edge: "end" };
    expect(editor.sent).toEqual([
      { request: { type: "setTransitionAtCut", ...edge, changes: { kind: "slide" } }, openingIdentity: 7 },
      { request: { type: "setTransitionAtCut", ...edge, changes: { direction: "up" } }, openingIdentity: 7 },
      { request: { type: "setTransitionAtCut", ...edge, changes: { durationTicks: 0.8 * SECOND } }, openingIdentity: 7 },
      { request: { type: "removeTransitionAtCut", ...edge }, openingIdentity: 7 },
    ]);
    // Without a transition, *None* again changes nothing.
    await tool.chooseKind("none");
    expect(editor.sent).toHaveLength(4);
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

describe("the preview", () => {
  it("plays a transition just chosen once, from a little before to a little after, then rests in its middle", async () => {
    const editor = standInEditor();
    const tool = new TransitionTool(editor);
    tool.openAtCut(1);
    void tool.chooseKind("fade");
    await settle();

    expect(editor.played).toEqual([[2.5 * SECOND, 4.5 * SECOND]]);
    expect(editor.playheadTicks).toBe(3 * SECOND);
    editor.endPlaying?.(true);
    await settle();
    expect(editor.playheadTicks).toBe(MIDDLE_OF_FADE);
  });

  it("starts again for another tile, and plays only the last of two tapped at once", async () => {
    const editor = standInEditor();
    const tool = new TransitionTool(editor);
    tool.openAtCut(1);
    void tool.chooseKind("fade");
    await settle();
    void tool.chooseKind("wipe");
    void tool.chooseKind("spin");
    await settle();

    expect(editor.sent).toHaveLength(3);
    expect(editor.played).toHaveLength(2);
    // The one stopped does not move the playhead.
    expect(editor.playheadTicks).toBe(3 * SECOND);
  });

  it("stays where the user paused it, and does not move once the sheet is closed", async () => {
    const editor = standInEditor();
    const tool = new TransitionTool(editor);
    tool.openAtCut(1);
    void tool.chooseKind("fade");
    await settle();
    editor.endPlaying?.(false);
    await settle();
    expect(editor.playheadTicks).toBe(3 * SECOND);

    void tool.chooseKind("wipe");
    await settle();
    tool.close();
    editor.endPlaying?.(true);
    await settle();
    expect(editor.playheadTicks).toBe(3 * SECOND);
  });

  it("plays nothing when the change was refused", async () => {
    const editor = standInEditor();
    editor.notices = null;
    const tool = new TransitionTool(editor);
    tool.openAtCut(1);
    await tool.chooseKind("fade");
    expect(editor.played).toEqual([]);
  });
});

describe("the durations offered", () => {
  it("stop at the last picture the clips have, and at a second and a half", () => {
    const editor = standInEditor();
    const tool = new TransitionTool(editor);
    tool.openAtCut(1);
    expect(tool.durationSteps.at(-1)).toBe(1.5 * SECOND);
    editor.view = projectView(7, true, 0.4 * SECOND);
    expect(tool.durationSteps).toHaveLength(4);
    expect(tool.durationSteps.at(-1)).toBe(0.4 * SECOND);
  });

  it("are none between clips too short: a tile then says so and sends nothing", async () => {
    const editor = standInEditor();
    editor.view = projectView(7, false, 0);
    const tool = new TransitionTool(editor);
    tool.openAtCut(1);
    await tool.chooseKind("fade");

    expect(tool.durationSteps).toEqual([]);
    expect(editor.sent).toEqual([]);
    expect(editor.notice).toBe(translate("transition.noRoom"));
  });
});

describe("every cut", () => {
  const applied = (skippedCutCount: number, cutCount = 2, heldFrameCutCount = 0): EditNotice[] => [
    { type: "transitionsApplied", cutCount, heldFrameCutCount, skippedCutCount },
  ];

  it("gets the sheet's transition, and the notice says how many were skipped", async () => {
    const editor = standInEditor();
    editor.view = projectView(7, true);
    const tool = new TransitionTool(editor);
    tool.openAtCut(1);
    const done = translate("transition.applied", { count: 2 });

    editor.notices = applied(0);
    await tool.applyToEveryCut();
    expect(editor.sent).toEqual([
      {
        request: { type: "applyTransitionAtEveryCut", trackId: 1, source: { type: "edge", clipId: 1, edge: "end" } },
        openingIdentity: 7,
      },
    ]);
    expect(editor.notice).toBe(done);

    editor.notices = applied(1);
    await tool.applyToEveryCut();
    expect(editor.notice).toBe(`${done} ${translate("transition.oneSkipped")}`);
    editor.notices = applied(3);
    await tool.applyToEveryCut();
    expect(editor.notice).toBe(`${done} ${translate("transition.skipped", { count: 3 })}`);
  });

  it("is counted in the singular when it is alone, and says when a last frame is held", async () => {
    const editor = standInEditor();
    editor.view = projectView(7, true);
    const tool = new TransitionTool(editor);
    tool.openAtCut(1);
    editor.notices = applied(0, 1);
    await tool.applyToEveryCut();
    expect(editor.notice).toBe(translate("transition.oneApplied"));
    editor.notices = applied(1, 4, 1);
    await tool.applyToEveryCut();
    expect(editor.notice).toBe(
      [translate("transition.applied", { count: 4 }), translate("transition.oneHeld"), translate("transition.oneSkipped")].join(" "),
    );
  });

  it("loses its transition from a cut without one", async () => {
    const editor = standInEditor();
    editor.view = projectView(7, true);
    const tool = new TransitionTool(editor);
    tool.openAtCut(2);
    expect(tool.transition).toBeNull();
    await tool.applyToEveryCut();

    expect(editor.sent).toEqual([{ request: { type: "removeTransitionsAtEveryCut", trackId: 1 }, openingIdentity: 7 }]);
    expect(editor.notice).toBe(translate("transition.allRemoved"));
  });

  it("is not offered when nothing would change", async () => {
    const editor = standInEditor();
    const tool = new TransitionTool(editor);
    tool.openAtCut(1);
    expect(tool.canApplyToEveryCut).toBe(false);
    await tool.applyToEveryCut();
    expect(editor.sent).toEqual([]);
    editor.view = projectView(7, true);
    expect(tool.canApplyToEveryCut).toBe(true);
  });
});
