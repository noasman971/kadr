// The clip menu (phase 9n, decision record 0153), with a stand-in editor and
// the back end mocked: each item is one request for the menu's clip and
// project, and the menu closes before it runs.

import { beforeEach, describe, expect, it, vi } from "vitest";

import type { ClipView, EditRequest, EditResponse, ProjectView } from "$desktop/api/types";
import { TICKS_PER_SECOND } from "$desktop/time/ticks";

const backend = vi.hoisted(() => ({
  pickMedia: vi.fn<(kind: string) => Promise<string | null>>(),
  replaceClipVideo:
    vi.fn<(clipId: number, mediaFileName: string | null, openingIdentity: number | null) => Promise<EditResponse | null>>(),
}));

vi.mock("../api/editorBackend", () => backend);

const { ClipMenuTool, replacementNoticeOf } = await import("./clipMenuTool.svelte");

const SECOND = TICKS_PER_SECOND;

function projectView(openingIdentity = 7, kind: ClipView["kind"] = "video"): ProjectView {
  const clip = {
    id: 2,
    trackId: 1,
    kind,
    hasPicture: kind !== "audio",
    name: "clip",
    startTicks: 0,
    durationTicks: 4 * SECOND,
    isFlippedHorizontally: false,
  } as unknown as ClipView;
  return {
    openingIdentity,
    revision: 1,
    settings: { canvasWidth: 1080, canvasHeight: 1920, frameRateNumerator: 30, frameRateDenominator: 1 },
    durationTicks: 4 * SECOND,
    tracks: [{ id: 1, kind: "video", clips: [clip] }],
  } as unknown as ProjectView;
}

function standInEditor() {
  const editor = {
    view: projectView() as ProjectView | null,
    playheadTicks: SECOND,
    notice: null as string | null,
    selected: [] as Array<number | null>,
    sent: [] as Array<{ request: EditRequest; openingIdentity: number | null }>,
    created: [] as number[],
    pause() {},
    select(clipId: number | null) {
      editor.selected.push(clipId);
    },
    async edit(request: EditRequest, openingIdentity: number | null) {
      editor.sent.push({ request, openingIdentity });
      return editor.created;
    },
    async editInTurn(requestFor: (view: ProjectView) => EditRequest | null, openingIdentity: number | null) {
      const request = editor.view && requestFor(editor.view);
      return request ? editor.edit(request, openingIdentity) : [];
    },
    whilePicking<Picked>(pick: () => Promise<Picked | null>) {
      return pick();
    },
    async sendChange(change: () => Promise<EditResponse | null>) {
      const response = await change();
      if (response) {
        editor.view = response.view;
      }
      return [];
    },
  };
  return editor;
}

beforeEach(() => {
  vi.resetAllMocks();
});

describe("the clip menu", () => {
  it("opens on a clip, selecting it", () => {
    const editor = standInEditor();
    const menu = new ClipMenuTool(editor);
    menu.open(2);
    expect(menu.isOpen).toBe(true);
    expect(editor.selected).toEqual([2]);
    expect(menu.canFreeze && menu.canMirror && menu.canReplace).toBe(true);
  });

  it("duplicates the clip and selects the copy, closing first", async () => {
    const editor = standInEditor();
    editor.created = [5];
    const menu = new ClipMenuTool(editor);
    menu.open(2);
    const duplicated = menu.duplicate();
    expect(menu.isOpen).toBe(false);
    await duplicated;
    expect(editor.sent).toEqual([{ request: { type: "duplicateClips", clipIds: [2] }, openingIdentity: 7 }]);
    expect(editor.selected).toEqual([2, 5]);
  });

  it("freezes the frame at the playhead and mirrors", async () => {
    const editor = standInEditor();
    const menu = new ClipMenuTool(editor);
    menu.open(2);
    await menu.freeze();
    menu.open(2);
    await menu.mirror();
    expect(editor.sent.map((sent) => sent.request)).toEqual([
      { type: "freezeFrame", clipId: 2, timeTicks: SECOND, durationTicks: 3 * SECOND },
      { type: "setClipFlip", clipId: 2, horizontally: true },
    ]);
  });

  it("offers no freeze frame nor replacement for a picture", () => {
    const editor = standInEditor();
    editor.view = projectView(7, "image");
    const menu = new ClipMenuTool(editor);
    menu.open(2);
    expect(menu.canFreeze).toBe(false);
    expect(menu.canReplace).toBe(false);
    expect(menu.canMirror).toBe(true);
  });

  it("replaces the video and says what the clip lost", async () => {
    const editor = standInEditor();
    const menu = new ClipMenuTool(editor);
    menu.open(2);
    const replaced = projectView();
    backend.pickMedia.mockResolvedValueOnce("VID_2.mp4");
    backend.replaceClipVideo.mockResolvedValueOnce({
      view: replaced,
      outcome: { createdClipIds: [], notices: [{ type: "mediaReplaced", removedEffectCount: 1, wasShortened: false }] },
    });
    await menu.replace();
    expect(backend.pickMedia).toHaveBeenCalledWith("video");
    expect(backend.replaceClipVideo).toHaveBeenCalledWith(2, "VID_2.mp4", 7);
    expect(editor.view).toBe(replaced);
    expect(editor.notice).toBe(replacementNoticeOf([{ type: "mediaReplaced", removedEffectCount: 1, wasShortened: false }]));
    expect(editor.notice).toContain("1");
  });

  it("replaces nothing when the picker is closed, and opens none for a video already in the app", async () => {
    const editor = standInEditor();
    const menu = new ClipMenuTool(editor);
    menu.open(2);
    backend.pickMedia.mockResolvedValueOnce(null);
    await menu.replace();
    expect(backend.replaceClipVideo).not.toHaveBeenCalled();

    menu.open(2);
    backend.replaceClipVideo.mockResolvedValueOnce(null);
    await menu.replace("VID_3.mp4");
    expect(backend.pickMedia).toHaveBeenCalledTimes(1);
    expect(backend.replaceClipVideo).toHaveBeenCalledWith(2, "VID_3.mp4", 7);
  });

  it("does nothing once another project is shown", async () => {
    const editor = standInEditor();
    const menu = new ClipMenuTool(editor);
    menu.open(2);
    editor.view = projectView(8);
    await menu.duplicate();
    expect(editor.sent).toEqual([]);
  });
});
