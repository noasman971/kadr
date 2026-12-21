// The mobile title tool (phase 9l, decision record 0150), with a stand-in
// editor and the back end mocked: what each change sends, and for which
// title and project.

import { beforeEach, describe, expect, it, vi } from "vitest";

import type { ClipView, EditRequest, EditResponse, ProjectView, TitleOverlay } from "$desktop/api/types";
import { TICKS_PER_SECOND, ticksPerFrame } from "$desktop/time/ticks";

const backend = vi.hoisted(() => ({
  getTitleOverlay: vi.fn<(clipId: number, timeTicks: number) => Promise<TitleOverlay | null>>(),
  applyTitleStyle: vi.fn<(clipId: number, name: string, openingIdentity: number | null) => Promise<EditResponse>>(),
}));

vi.mock("../api/editorBackend", () => backend);

const { TitleTool } = await import("./titleTool.svelte");

const SECOND = TICKS_PER_SECOND;
const FRAME = ticksPerFrame({ numerator: 30, denominator: 1 });

/** A title "Hello" from 1 s to 4 s on track 2, over a main track's video. */
function projectView(openingIdentity = 7, withTitle = true): ProjectView {
  const title = {
    id: 5,
    trackId: 2,
    kind: "text",
    name: "Hello",
    startTicks: SECOND,
    durationTicks: 3 * SECOND,
    text: { text: "Hello", color: "#ffffffff", fontSize: 96, isBold: false },
    textAnimations: { entry: null, exit: null },
    positionX: { constantValue: 0, keyframes: [] },
    positionY: { constantValue: 0, keyframes: [] },
    scale: { constantValue: 1, keyframes: [] },
    rotation: { constantValue: 0, keyframes: [] },
  } as unknown as ClipView;
  return {
    openingIdentity,
    revision: 1,
    settings: { canvasWidth: 1080, canvasHeight: 1920, frameRateNumerator: 30, frameRateDenominator: 1 },
    durationTicks: 10 * SECOND,
    media: [],
    tracks: [
      { id: 2, kind: "video", name: "Titles", clips: withTitle ? [title] : [] },
      { id: 1, kind: "video", name: "Video", clips: [{ id: 3, trackId: 1, kind: "video", startTicks: 0, durationTicks: 10 * SECOND }] },
    ],
  } as unknown as ProjectView;
}

/** The editor the tool works for: its view, playhead and selection, and the edits it was asked for. */
function standInEditor() {
  const editor = {
    view: projectView() as ProjectView | null,
    playheadTicks: 2 * SECOND,
    selectedClipId: null as number | null,
    sent: [] as Array<{ request: EditRequest; openingIdentity: number | null }>,
    changes: 0,
    select(clipId: number | null) {
      editor.selectedClipId = clipId;
    },
    seek(ticks: number) {
      editor.playheadTicks = ticks;
    },
    pause() {},
    async edit(request: EditRequest, openingIdentity: number | null) {
      editor.sent.push({ request, openingIdentity });
      return request.type === "addTitle" ? [9] : [];
    },
    async sendChange(change: () => Promise<EditResponse>) {
      editor.changes += 1;
      await change();
      return [];
    },
  };
  return editor;
}

beforeEach(() => {
  backend.getTitleOverlay.mockReset();
  backend.applyTitleStyle.mockReset();
});

describe("a new title", () => {
  it("is added at the playhead's frame with its words and kind, then selected", async () => {
    const editor = standInEditor();
    editor.playheadTicks = 2 * SECOND + FRAME / 3;
    const tool = new TitleTool(editor);
    tool.openNewTitle();
    expect(tool.sheet).toBe("newTitle");

    await tool.addTitle("Hi there", "bigWord");

    expect(editor.sent).toEqual([
      { request: { type: "addTitle", startTicks: 2 * SECOND, text: "Hi there", style: "bigWord" }, openingIdentity: 7 },
    ]);
    expect(editor.selectedClipId).toBe(9);
    expect(tool.sheet).toBe("closed");
  });

  it("is not added to a project opened while its words were typed", async () => {
    const editor = standInEditor();
    const tool = new TitleTool(editor);
    tool.openNewTitle();
    editor.view = projectView(8);

    await tool.addTitle("Hi", "title");

    expect(editor.sent).toEqual([]);
  });
});

describe("the selected title", () => {
  it("comes onto the preview when selected elsewhere", () => {
    const editor = standInEditor();
    editor.playheadTicks = 6 * SECOND;
    editor.selectedClipId = 5;
    new TitleTool(editor).showSelected();
    expect(editor.playheadTicks).toBe(SECOND);
  });

  it("gets its new words, and nothing for the same ones", async () => {
    const editor = standInEditor();
    editor.selectedClipId = 5;
    const tool = new TitleTool(editor);
    tool.open("words");
    await tool.saveWords("Hello");
    tool.open("words");
    await tool.saveWords("Bonjour");

    expect(editor.sent).toEqual([
      { request: { type: "setClipText", clipId: 5, changes: { text: "Bonjour" } }, openingIdentity: 7 },
    ]);
  });

  it("changes colour, size and bold only when they change", async () => {
    const editor = standInEditor();
    editor.selectedClipId = 5;
    const tool = new TitleTool(editor);
    tool.open("style");
    await tool.setColor("#FFFFFF");
    await tool.setColor("#FFD400");
    await tool.setFontSize(96.2);
    await tool.setFontSize(140.6);
    await tool.setBold(false);
    await tool.setBold(true);

    expect(editor.sent.map((sent) => sent.request)).toEqual([
      { type: "setClipText", clipId: 5, changes: { color: "#FFD400" } },
      { type: "setClipText", clipId: 5, changes: { fontSize: 141 } },
      { type: "setClipText", clipId: 5, changes: { bold: true } },
    ]);
  });

  it("takes a built-in look in order with the edits, for the project the sheet was opened on", async () => {
    const editor = standInEditor();
    editor.selectedClipId = 5;
    backend.applyTitleStyle.mockResolvedValue({} as EditResponse);
    const tool = new TitleTool(editor);
    tool.open("style");

    await tool.applyLook("neon");

    expect(editor.changes).toBe(1);
    expect(backend.applyTitleStyle).toHaveBeenCalledWith(5, "neon", 7);
  });

  it("gets its animations through the computer's edits", async () => {
    const editor = standInEditor();
    editor.selectedClipId = 5;
    const tool = new TitleTool(editor);
    tool.open("animation");

    await tool.animations?.chooseKind("start", "pop");
    await tool.animations?.setDuration("end", 0.5);

    expect(editor.sent.map((sent) => sent.request)).toEqual([
      { type: "setTextAnimation", clipId: 5, edge: "start", changes: { kind: "pop" } },
      { type: "setTextAnimation", clipId: 5, edge: "end", changes: { durationTicks: SECOND / 2 } },
    ]);
  });

  it("is placed by fingers in one edit, at the playhead, naming only what changed", async () => {
    const editor = standInEditor();
    const tool = new TitleTool(editor);
    const before = { positionX: 0, positionY: 0, scale: 1, rotation: 0 };

    await tool.place(5, before, { ...before, positionX: 120.04, positionY: -80 });
    await tool.place(5, before, before);

    expect(editor.sent).toEqual([
      {
        request: {
          type: "setClipValues",
          clipId: 5,
          changes: [
            { value: "positionX", amount: 120 },
            { value: "positionY", amount: -80 },
          ],
          timeTicks: 2 * SECOND,
        },
        openingIdentity: 7,
      },
    ]);
  });

  it("keeps the box of the last moment asked, not of an older answer", async () => {
    const editor = standInEditor();
    editor.selectedClipId = 5;
    const tool = new TitleTool(editor);
    let answerFirst: (overlay: TitleOverlay | null) => void = () => undefined;
    const box = (x: number): TitleOverlay => ({ clipId: 5, pictureWidth: 100, pictureHeight: 50, pictureToCanvas: [1, 0, 0, 1, x, 0] });
    backend.getTitleOverlay
      .mockReturnValueOnce(new Promise((resolve) => (answerFirst = resolve)))
      .mockResolvedValueOnce(box(2));

    const first = tool.refreshOverlay();
    await tool.refreshOverlay();
    answerFirst(box(1));
    await first;

    expect(tool.overlay?.pictureToCanvas[4]).toBe(2);
  });

  it("closes its sheet once it is gone", () => {
    const editor = standInEditor();
    editor.selectedClipId = 5;
    const tool = new TitleTool(editor);
    tool.open("style");
    editor.view = projectView(7, false);
    tool.viewChanged();
    expect(tool.sheet).toBe("closed");
  });
});
