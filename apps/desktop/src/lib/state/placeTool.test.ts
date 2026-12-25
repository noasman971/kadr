import { beforeEach, describe, expect, it, vi } from "vitest";

import type { ClipOverlay, ClipView, EditRequest, EditResponse, ProjectView, PropertyView, TitleOverlay } from "../api/types";
import { valueAt } from "../keyframes/keyframes";

const backend = vi.hoisted(() => ({
  applyEdit: vi.fn<(request: EditRequest, openingIdentity: number | null) => Promise<EditResponse>>(),
  getTitleOverlay: vi.fn<(clipId: number, timeTicks: number) => Promise<TitleOverlay | null>>(),
  getClipOverlay: vi.fn<(clipId: number, timeTicks: number) => Promise<ClipOverlay | null>>(),
}));

vi.mock("../api/backend", () => ({ backend }));
vi.mock("./toasts.svelte", () => ({ toasts: { show: vi.fn() } }));
vi.mock("./playback.svelte", () => ({ playback: { isPlaying: false, isStarting: false, pause: vi.fn() } }));

const { editor } = await import("./editor.svelte");
const { blurTool } = await import("./blurTool.svelte");
const { placeTool } = await import("./placeTool.svelte");

const SECOND = 705_600_000;
const VIDEO = 1;
const OVERLAY = 2;
const TITLE = 3;
/** Shown one screen pixel for two canvas pixels. */
const SCREEN_SCALE = 0.5;
const NO_KEY = { isFree: false, isSteady: false };
const CTRL = { isFree: true, isSteady: false };
/** Each clip's picture, before its scale. */
const PICTURE_SIZES: Record<number, { width: number; height: number }> = {
  [VIDEO]: { width: 1920, height: 1080 },
  [OVERLAY]: { width: 600, height: 400 },
  [TITLE]: { width: 400, height: 100 },
};

function still(value: number): PropertyView {
  return { value, keyframes: [] };
}

function clip(id: number, kind: ClipView["kind"], place: Partial<ClipView> = {}): ClipView {
  return {
    id,
    trackId: id,
    kind,
    name: `clip ${id}`,
    startTicks: 0,
    durationTicks: 10 * SECOND,
    hasPicture: true,
    positionX: still(0),
    positionY: still(0),
    scale: still(1),
    rotation: still(0),
    trackedBlurs: [],
    ...place,
  } as unknown as ClipView;
}

function projectOf(clips: ClipView[], place: Partial<ProjectView> = {}): ProjectView {
  return {
    openingIdentity: 1,
    revision: 1,
    name: "p",
    filePath: "p.kadr",
    settings: { canvasWidth: 1920, canvasHeight: 1080, frameRateNumerator: 30, frameRateDenominator: 1 },
    durationTicks: 10 * SECOND,
    media: [],
    tracks: clips.map((shown) => ({ id: shown.id, kind: "video", isHidden: false, clips: [shown] })),
    undoLabel: null,
    redoLabel: null,
    ...place,
  } as unknown as ProjectView;
}

/** A title over an overlay on the left, over the video. */
function project(place: Partial<ProjectView> = {}): ProjectView {
  return projectOf(
    [clip(TITLE, "text", { positionY: still(300) }), clip(OVERLAY, "video", { positionX: still(-520) }), clip(VIDEO, "video")],
    place,
  );
}

function clipShown(clipId: number): ClipView {
  const found = editor.view?.tracks.flatMap((track) => track.clips).find((candidate) => candidate.id === clipId);
  if (!found) {
    throw new Error(`no clip ${clipId}`);
  }
  return found;
}

/** Where a clip's picture is, from its values as the project has them (never turned here). */
function matrixOf(clipId: number, ticks: number): [number, number, number, number, number, number] {
  const shown = clipShown(clipId);
  const { width, height } = PICTURE_SIZES[clipId]!;
  const scale = valueAt(shown.scale, ticks);
  return [
    scale,
    0,
    0,
    scale,
    960 + valueAt(shown.positionX, ticks) - (width * scale) / 2,
    540 + valueAt(shown.positionY, ticks) - (height * scale) / 2,
  ];
}

/** The project after `request`, as the back end makes it. */
function editedView(request: EditRequest): ProjectView {
  const view = editor.view!;
  if (request.type !== "setClipValues") {
    return { ...view, revision: view.revision + 1 };
  }
  const changed = Object.fromEntries(request.changes.map(({ value, amount }) => [value, still(amount)]));
  return {
    ...view,
    revision: view.revision + 1,
    tracks: view.tracks.map((track) => ({
      ...track,
      clips: track.clips.map((shown) => (shown.id === request.clipId ? { ...shown, ...changed } : shown)),
    })),
  };
}

const answer = (view: ProjectView): EditResponse => ({ view, outcome: { createdClipIds: [], notices: [] } }) as unknown as EditResponse;
const sent = (): EditRequest[] => backend.applyEdit.mock.calls.map(([request]) => request);
/** Lets every answer already on its way come. */
const settled = (): Promise<void> => new Promise((resolve) => setTimeout(resolve, 0));

async function choose(clipId: number): Promise<void> {
  editor.selectedClipIds = [clipId];
  await placeTool.refresh();
}

beforeEach(() => {
  backend.applyEdit.mockReset().mockImplementation(async (request) => answer(editedView(request)));
  backend.getTitleOverlay.mockReset().mockImplementation(async (clipId, ticks) => {
    const { width, height } = PICTURE_SIZES[clipId]!;
    return { clipId, pictureWidth: width, pictureHeight: height, pictureToCanvas: matrixOf(clipId, ticks) };
  });
  backend.getClipOverlay.mockReset().mockImplementation(async (clipId, ticks) => {
    const { width, height } = PICTURE_SIZES[clipId]!;
    return { clipId, sourceToCanvas: matrixOf(clipId, ticks), visibleSource: [0, 0, width, height] } as unknown as ClipOverlay;
  });
  editor.showProject(project());
});

describe("a click on the preview", () => {
  async function clickAt(x: number, y: number): Promise<void> {
    placeTool.press("move", { x, y }, NO_KEY, SCREEN_SCALE);
    placeTool.move({ x: x + 4, y }, NO_KEY);
    await placeTool.release();
  }

  it("chooses what is on top there, and sends nothing", async () => {
    await clickAt(960, 840);
    expect(editor.selectedClipIds).toEqual([TITLE]);
    await clickAt(460, 540);
    expect(editor.selectedClipIds).toEqual([OVERLAY]);
    await clickAt(1800, 100);
    expect(editor.selectedClipIds).toEqual([VIDEO]);
    expect(placeTool.trial).toBeNull();
    expect(backend.applyEdit).not.toHaveBeenCalled();
  });

  it("beside everything lets the choice go", async () => {
    editor.showProject(projectOf([clip(TITLE, "text")]));
    await choose(TITLE);
    await clickAt(100, 100);
    expect(editor.selectedClipIds).toEqual([]);
  });

  it("does not find what is not shown then: later, hidden, or a sound", async () => {
    editor.showProject(projectOf([clip(TITLE, "text", { startTicks: 5 * SECOND, durationTicks: 5 * SECOND }), clip(VIDEO, "video")]));
    await clickAt(960, 540);
    expect(editor.selectedClipIds).toEqual([VIDEO]);
    await choose(TITLE);
    expect(placeTool.clip).toBeNull();
    expect(placeTool.box).toBeNull();
  });

  it("twice on a title puts the caret in its words, and not on a video", async () => {
    await placeTool.editWordsAt({ x: 1800, y: 100 }, SCREEN_SCALE);
    expect(editor.clipToFocusForText).toBeNull();
    await placeTool.editWordsAt({ x: 960, y: 840 }, SCREEN_SCALE);
    expect(editor.clipToFocusForText).toBe(TITLE);
    expect(editor.selectedClipIds).toEqual([TITLE]);
    editor.clipToFocusForText = null;
  });
});

describe("a press that moves", () => {
  it("draws the element where the mouse is, then sends one edit", async () => {
    await choose(TITLE);
    placeTool.press("move", { x: 960, y: 840 }, CTRL, SCREEN_SCALE);
    await settled();
    placeTool.move({ x: 1000, y: 860 }, CTRL);
    placeTool.move({ x: 1060, y: 870 }, CTRL);
    const trial = {
      type: "setClipValues",
      clipId: TITLE,
      changes: [
        { value: "positionX", amount: 100 },
        { value: "positionY", amount: 330 },
      ],
      timeTicks: 0,
    };
    expect(placeTool.trial).toEqual(trial);
    expect(placeTool.box?.matrix.slice(4)).toEqual([860, 820]);
    expect(placeTool.readout).toMatchObject({ kind: "move", values: { positionX: 100, positionY: 330 } });
    expect(backend.applyEdit).not.toHaveBeenCalled();
    await placeTool.release();
    expect(backend.applyEdit.mock.calls).toEqual([[trial, 1]]);
    expect(placeTool.trial).toBeNull();
    expect(placeTool.readout).toBeNull();
    // The project's own place is the one the mouse left it at.
    expect(placeTool.box?.matrix.slice(4)).toEqual([860, 820]);
  });

  it("takes at once what was not chosen", async () => {
    placeTool.press("move", { x: 460, y: 540 }, CTRL, SCREEN_SCALE);
    // The mouse is quicker than the answers.
    placeTool.move({ x: 500, y: 540 }, CTRL);
    expect(placeTool.trial).toBeNull();
    await settled();
    expect(editor.selectedClipIds).toEqual([OVERLAY]);
    expect(placeTool.trial).toMatchObject({ clipId: OVERLAY, changes: [{ value: "positionX", amount: -480 }] });
    await placeTool.release();
    expect(sent()).toHaveLength(1);
  });

  it("lands on the guides of the canvas and of the others, and Ctrl frees it", async () => {
    await choose(TITLE);
    placeTool.press("move", { x: 960, y: 840 }, NO_KEY, SCREEN_SCALE);
    await settled();
    placeTool.move({ x: 960, y: 548 }, NO_KEY);
    expect(placeTool.trial).toMatchObject({ changes: [{ value: "positionY", amount: 0 }] });
    expect(placeTool.guides.map(({ direction, at }) => [direction, at])).toEqual([
      ["upright", 960],
      ["level", 540],
    ]);
    placeTool.changeKeys(CTRL);
    expect(placeTool.trial).toMatchObject({ changes: [{ value: "positionY", amount: 8 }] });
    expect(placeTool.guides).toEqual([]);
    placeTool.cancel();
  });

  it("waits for the value a field of the inspector sends as it loses the focus", async () => {
    await choose(TITLE);
    void editor.edit({ type: "setClipValues", clipId: TITLE, changes: [{ value: "positionX", amount: 50 }], timeTicks: 0 });
    placeTool.press("move", { x: 1010, y: 840 }, CTRL, SCREEN_SCALE);
    placeTool.move({ x: 1030, y: 840 }, CTRL);
    await placeTool.release();
    expect(sent()).toHaveLength(2);
    expect(sent()[1]).toMatchObject({ changes: [{ value: "positionX", amount: 70 }] });
  });

  it("starts from the value at the playhead of an animated clip, and sends a keyframe's moment", async () => {
    const curve = { type: "linear" as const };
    const sliding: PropertyView = {
      value: 0,
      keyframes: [
        { offsetTicks: 0, value: 0, curve },
        { offsetTicks: 2 * SECOND, value: 200, curve },
      ],
    };
    editor.showProject(projectOf([clip(TITLE, "text", { positionX: sliding })]));
    editor.seek(SECOND);
    await choose(TITLE);
    placeTool.press("move", { x: 1060, y: 540 }, CTRL, SCREEN_SCALE);
    placeTool.move({ x: 1090, y: 540 }, CTRL);
    await placeTool.release();
    expect(sent()).toEqual([
      { type: "setClipValues", clipId: TITLE, changes: [{ value: "positionX", amount: 130 }], timeTicks: SECOND },
    ]);
  });
});

describe("the handles", () => {
  it("resize with a corner and turn with the round one", async () => {
    await choose(TITLE);
    placeTool.press("resize", { x: 1160, y: 890 }, CTRL, SCREEN_SCALE);
    placeTool.move({ x: 1360, y: 940 }, CTRL);
    await placeTool.release();
    expect(sent()[0]).toMatchObject({ clipId: TITLE, changes: [{ value: "scale", amount: 2 }] });

    placeTool.press("turn", { x: 960, y: 700 }, CTRL, SCREEN_SCALE);
    await settled();
    // Round by the right, three quarters of a turn.
    for (const point of [{ x: 1100, y: 840 }, { x: 960, y: 980 }, { x: 820, y: 840 }]) {
      placeTool.move(point, CTRL);
    }
    expect(placeTool.readout).toMatchObject({ kind: "turn", values: { rotation: 270 } });
    await placeTool.release();
    expect(sent()[1]).toMatchObject({ clipId: TITLE, changes: [{ value: "rotation", amount: 270 }] });
  });

  it("do nothing for a mere click", async () => {
    await choose(VIDEO);
    placeTool.press("resize", { x: 960, y: 840 }, NO_KEY, SCREEN_SCALE);
    await placeTool.release();
    expect(editor.selectedClipIds).toEqual([VIDEO]);
    expect(backend.applyEdit).not.toHaveBeenCalled();
  });
});

describe("a press that ends without placing anything", () => {
  async function draggedTitle(): Promise<void> {
    await choose(TITLE);
    placeTool.press("move", { x: 960, y: 840 }, NO_KEY, SCREEN_SCALE);
    await settled();
    placeTool.move({ x: 1100, y: 700 }, NO_KEY);
    expect(placeTool.trial).not.toBeNull();
  }

  async function expectNothingSent(): Promise<void> {
    expect(placeTool.trial).toBeNull();
    expect(placeTool.isHeld).toBe(false);
    await placeTool.release();
    expect(sent().filter((request) => request.type === "setClipValues")).toEqual([]);
  }

  it("is one cancelled with Escape, which puts the element back", async () => {
    await draggedTitle();
    placeTool.cancel();
    expect(placeTool.box?.matrix.slice(4)).toEqual([760, 790]);
    await expectNothingSent();
  });

  it("is one during which another edit arrives", async () => {
    await draggedTitle();
    await editor.edit({ type: "removeClips", clipIds: [], closeGaps: false });
    await expectNothingSent();
  });

  it("is one during which another project opens", async () => {
    await draggedTitle();
    editor.showProject(project({ openingIdentity: 2 }));
    await expectNothingSent();
    expect(placeTool.box).toBeNull();
  });

  it("is one the playhead or another tool takes the element from", async () => {
    await draggedTitle();
    editor.seek(SECOND);
    placeTool.checkHeld();
    await expectNothingSent();
    await draggedTitle();
    blurTool.phase = "drawing";
    placeTool.checkHeld();
    expect(placeTool.isOn).toBe(false);
    blurTool.phase = "off";
    await expectNothingSent();
  });

  it("is one started beside everything", async () => {
    editor.showProject(projectOf([clip(TITLE, "text")]));
    placeTool.press("move", { x: 100, y: 100 }, NO_KEY, SCREEN_SCALE);
    placeTool.move({ x: 300, y: 300 }, NO_KEY);
    await placeTool.release();
    await expectNothingSent();
  });
});

describe("the arrow keys", () => {
  it("make one undo step of presses close together", async () => {
    await choose(TITLE);
    vi.useFakeTimers();
    try {
      expect(placeTool.nudge({ x: 1, y: 0 }, SCREEN_SCALE)).toBe(true);
      vi.advanceTimersByTime(400);
      placeTool.nudge({ x: 1, y: 0 }, SCREEN_SCALE);
      placeTool.nudge({ x: 0, y: -10 }, SCREEN_SCALE);
      expect(placeTool.box?.matrix.slice(4)).toEqual([762, 780]);
      vi.advanceTimersByTime(499);
      expect(backend.applyEdit).not.toHaveBeenCalled();
      vi.advanceTimersByTime(1);
    } finally {
      vi.useRealTimers();
    }
    await settled();
    expect(sent()).toEqual([
      {
        type: "setClipValues",
        clipId: TITLE,
        changes: [
          { value: "positionX", amount: 2 },
          { value: "positionY", amount: 290 },
        ],
        timeTicks: 0,
      },
    ]);
  });

  it("go on from where the last ones left it, though not answered yet", async () => {
    await choose(TITLE);
    placeTool.nudge({ x: 10, y: 0 }, SCREEN_SCALE);
    placeTool.finishNudges();
    placeTool.nudge({ x: 10, y: 0 }, SCREEN_SCALE);
    placeTool.finishNudges();
    await settled();
    expect(sent().map((request) => request.type === "setClipValues" && request.changes)).toEqual([
      [{ value: "positionX", amount: 10 }],
      [{ value: "positionX", amount: 20 }],
    ]);
    expect(clipShown(TITLE).positionX.value).toBe(20);
    expect(placeTool.trial).toBeNull();
  });

  it("are the editor's when nothing is chosen, or only something not shown", async () => {
    expect(placeTool.nudge({ x: 1, y: 0 }, SCREEN_SCALE)).toBe(false);
    await choose(TITLE);
    editor.selectedClipIds = [TITLE, VIDEO];
    expect(placeTool.nudge({ x: 1, y: 0 }, SCREEN_SCALE)).toBe(false);
  });
});
