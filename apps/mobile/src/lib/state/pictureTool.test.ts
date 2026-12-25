// The mobile picture tool (phase 9n, decision record 0153), with a stand-in
// editor and the back end mocked: what each change sends, for which clip and
// project, and how a stabilisation's events land.

import { beforeEach, describe, expect, it, vi } from "vitest";

import type { RgbaPicture } from "$desktop/api/binaryMessages";
import type { ClipOverlay, ClipView, EditNotice, EditRequest, EditResponse, ProjectView, StabilizationEvent } from "$desktop/api/types";
import { TICKS_PER_SECOND } from "$desktop/time/ticks";

const backend = vi.hoisted(() => ({
  getClipOverlay: vi.fn<(clipId: number, timeTicks: number) => Promise<ClipOverlay | null>>(),
  pickLookFile: vi.fn<() => Promise<string | null>>(),
  getLookTiles: vi.fn<(clipId: number, timeTicks: number, openingIdentity: number | null) => Promise<RgbaPicture[]>>(),
  chooseReadyLook: vi.fn<(clipId: number, lookId: string, openingIdentity: number | null) => Promise<EditResponse>>(),
  chooseClipLutFile: vi.fn<(clipId: number, fileName: string, openingIdentity: number | null) => Promise<EditResponse>>(),
  pickClipColor: vi.fn<(clipId: number, timeTicks: number, sourceX: number, sourceY: number) => Promise<string>>(),
  startClipStabilization:
    vi.fn<(clipId: number, openingIdentity: number | null, onEvent: (event: StabilizationEvent) => void) => Promise<void>>(),
  cancelClipStabilization: vi.fn<() => Promise<void>>(),
}));

vi.mock("../api/editorBackend", () => backend);

const { PictureTool, quarterTurnFrom } = await import("./pictureTool.svelte");
const { translate, translateDesktopText } = await import("../i18n/translate");

const SECOND = TICKS_PER_SECOND;
/** A second clip of the main track. */
const OTHER_CLIP = 3;
const constant = (value: number) => ({ value, keyframes: [] });

function videoClip(changes: Partial<ClipView> = {}): ClipView {
  return {
    id: 2,
    trackId: 1,
    kind: "video",
    hasPicture: true,
    name: "clip",
    startTicks: 0,
    durationTicks: 5 * SECOND,
    positionX: constant(0),
    positionY: constant(0),
    scale: constant(1),
    rotation: constant(80),
    opacity: constant(1),
    crop: { left: 0, top: 0, right: 0, bottom: 0 },
    trackedBlurs: [],
    isFlippedHorizontally: false,
    isFlippedVertically: true,
    colorAdjustment: null,
    colorLut: null,
    sharpen: null,
    vignette: null,
    stabilization: null,
    ...changes,
  } as unknown as ClipView;
}

function projectView(openingIdentity = 7, clip: ClipView = videoClip()): ProjectView {
  return {
    openingIdentity,
    revision: 1,
    settings: { canvasWidth: 1080, canvasHeight: 1920, frameRateNumerator: 30, frameRateDenominator: 1 },
    durationTicks: 5 * SECOND,
    tracks: [{ id: 1, kind: "video", clips: [clip, videoClip({ id: OTHER_CLIP, startTicks: 5 * SECOND })] }],
  } as unknown as ProjectView;
}

function standInEditor() {
  const editor = {
    view: projectView() as ProjectView | null,
    playheadTicks: SECOND,
    selectedClipId: 2 as number | null,
    notice: null as string | null,
    failure: null as string | null,
    /** What was said with an Undo. */
    saidWithUndo: [] as string[],
    /** How many clips *On every clip* finds different. */
    changedClipCount: 1,
    sent: [] as Array<{ request: EditRequest; openingIdentity: number | null }>,
    accepted: [] as ProjectView[],
    pause() {},
    sayWithUndo(words: string) {
      editor.saidWithUndo.push(words);
    },
    seek(ticks: number) {
      editor.playheadTicks = ticks;
    },
    async edit(request: EditRequest, openingIdentity: number | null) {
      editor.sent.push({ request, openingIdentity });
      return [];
    },
    async editForNotices(request: EditRequest, openingIdentity: number | null): Promise<EditNotice[] | null> {
      editor.sent.push({ request, openingIdentity });
      const { changedClipCount } = editor;
      return request.type === "copySettingsToClips"
        ? [{ type: "settingsCopied", setting: request.setting, clipCount: 1, changedClipCount }]
        : [];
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
    acceptAnalysisView(view: ProjectView) {
      editor.accepted.push(view);
      editor.view = view;
    },
  };
  return editor;
}

beforeEach(() => {
  vi.resetAllMocks();
  backend.getClipOverlay.mockResolvedValue(null);
});

describe("the picture sheet", () => {
  it("opens on the selected clip and sends its changes for that clip and project", async () => {
    const editor = standInEditor();
    const tool = new PictureTool(editor);
    tool.open("color");
    expect(tool.phase).toBe("sheet");

    // The selection changes; the sheet still works on clip 2 of opening 7.
    editor.selectedClipId = null;
    await tool.setColor({ exposure: 0.5 });
    await tool.setBlendMode("screen");
    expect(editor.sent).toEqual([
      { request: { type: "setClipColor", clipId: 2, changes: { exposure: 0.5 } }, openingIdentity: 7 },
      { request: { type: "setClipBlendMode", clipId: 2, blendMode: "screen" }, openingIdentity: 7 },
    ]);
  });

  it("opens where it was left for the same clip, on the colour for another", () => {
    const editor = standInEditor();
    const tool = new PictureTool(editor);
    tool.open();
    expect(tool.tab).toBe("color");
    tool.chooseTab("blend");
    tool.close();
    tool.open();
    expect(tool.tab).toBe("blend");

    tool.close();
    editor.view = projectView(7, videoClip({ id: 5 }));
    editor.selectedClipId = 5;
    tool.open();
    expect(tool.tab).toBe("color");
  });

  it("does not open on a title or with nothing selected", () => {
    const editor = standInEditor();
    editor.view = projectView(7, videoClip({ kind: "text" }));
    const tool = new PictureTool(editor);
    tool.open();
    expect(tool.phase).toBe("closed");
  });

  it("brings the playhead onto its clip, so that the preview shows what changes", () => {
    const editor = standInEditor();
    editor.view = projectView(7, videoClip({ startTicks: 2 * SECOND }));
    const tool = new PictureTool(editor);
    tool.open();
    expect(editor.playheadTicks).toBe(2 * SECOND);
    tool.close();
    editor.playheadTicks = 3 * SECOND;
    tool.open();
    expect(editor.playheadTicks).toBe(3 * SECOND);
  });

  it("closes, sending nothing more, once another project is shown", async () => {
    const editor = standInEditor();
    const tool = new PictureTool(editor);
    tool.open();
    editor.view = projectView(8);
    tool.viewChanged();
    expect(tool.phase).toBe("closed");
    await tool.setColor({ contrast: 1.5 });
    expect(editor.sent).toEqual([]);
  });

  it("mirrors the side asked, and turns a quarter at the playhead", async () => {
    const editor = standInEditor();
    const tool = new PictureTool(editor);
    tool.open("frame");
    await tool.mirror("vertically");
    await tool.turnQuarter();
    expect(editor.sent.map((sent) => sent.request)).toEqual([
      { type: "setClipFlip", clipId: 2, vertically: false },
      { type: "setClipValues", clipId: 2, changes: [{ value: "rotation", amount: 170 }], timeTicks: SECOND },
    ]);
    expect(quarterTurnFrom(170)).toBe(-100);
  });

  it("sends a crop's changed sides only", async () => {
    const editor = standInEditor();
    const tool = new PictureTool(editor);
    tool.open("frame");
    tool.startCropping();
    expect(tool.phase).toBe("cropping");
    const before = { left: 0, top: 0, right: 0, bottom: 0 };
    await tool.crop(before, { ...before, right: 0.25 });
    tool.finishCropping();
    expect(tool.phase).toBe("sheet");
    expect(editor.sent.map((sent) => sent.request)).toEqual([{ type: "setClipCrop", clipId: 2, changes: { right: 0.25 } }]);
  });
});

describe("on every clip", () => {
  it("gives the video's other clips what the shown part sets", async () => {
    const editor = standInEditor();
    const tool = new PictureTool(editor);
    tool.open("look");
    await tool.copyToOtherClips();
    tool.chooseTab("background");
    await tool.copyToOtherClips();
    expect(editor.sent).toEqual([
      { request: { type: "copySettingsToClips", clipId: 2, setting: "look" }, openingIdentity: 7 },
      { request: { type: "copySettingsToClips", clipId: 2, setting: "background" }, openingIdentity: 7 },
    ]);
    expect(editor.saidWithUndo).toEqual([
      translateDesktopText("looks.copied.look.one"),
      translateDesktopText("looks.copied.background.one"),
    ]);

    // Its frame is its own.
    tool.chooseTab("frame");
    expect(tool.copiedSetting).toBeNull();
    await tool.copyToOtherClips();
    expect(editor.sent).toHaveLength(2);
  });

  it("offers no Undo when the other clips were like this one already", async () => {
    const editor = standInEditor();
    editor.changedClipCount = 0;
    const tool = new PictureTool(editor);
    tool.open("look");
    await tool.copyToOtherClips();
    expect(editor.notice).toBe(translateDesktopText("looks.copied.look.already"));
    expect(editor.saidWithUndo).toEqual([]);
  });

  it("is not offered for a lone clip, nor for one laid over the video", () => {
    const editor = standInEditor();
    const tool = new PictureTool(editor);
    tool.open("color");
    expect(tool.copiedSetting).toBe("color");
    const alone = projectView();
    alone.tracks[0]!.clips.pop();
    editor.view = alone;
    expect(tool.copiedSetting).toBeNull();

    editor.view = projectView();
    const overlays = [videoClip({ id: 9, trackId: 4 }), videoClip({ id: 10, trackId: 4, startTicks: 6 * SECOND })];
    // The main video is the lowest track, which the view lists last.
    editor.view.tracks.unshift({ id: 4, kind: "video", clips: overlays } as unknown as ProjectView["tracks"][number]);
    editor.selectedClipId = 9;
    tool.close();
    tool.open("look");
    expect(tool.clip?.id).toBe(9);
    expect(tool.copiedSetting).toBeNull();
  });
});

describe("a colour look", () => {
  it("of Kadr's own is chosen on a tile, and taken away by the first one", async () => {
    const editor = standInEditor();
    const tool = new PictureTool(editor);
    tool.open("look");
    await tool.chooseLookTile("none");
    expect(editor.sent).toEqual([]);

    const colorLut = { filePath: "/data/Looks/kadr-look-night.cube", strength: 0.7 } as ClipView["colorLut"];
    const view = projectView(7, videoClip({ colorLut }));
    backend.chooseReadyLook.mockResolvedValueOnce({ view, outcome: { createdClipIds: [], notices: [] } });
    await tool.chooseLookTile("night");
    expect(backend.chooseReadyLook).toHaveBeenCalledWith(2, "night", 7);
    // Already on it: nothing more is sent.
    await tool.chooseLookTile("night");
    expect(backend.chooseReadyLook).toHaveBeenCalledTimes(1);

    await tool.chooseLookTile("none");
    expect(editor.sent.map((sent) => sent.request)).toEqual([{ type: "removeClipLut", clipId: 2 }]);
  });

  it("tapped just after another one is the look kept", async () => {
    const editor = standInEditor();
    // As the session does: one change at a time, in the order asked.
    let last: Promise<unknown> = Promise.resolve();
    const inOrder = <Result>(change: () => Promise<Result>) => {
      const result = last.then(change);
      last = result;
      return result;
    };
    const { sendChange, editInTurn } = editor;
    editor.sendChange = (change) => inOrder(() => sendChange(change));
    editor.editInTurn = (requestFor, openingIdentity) => inOrder(() => editInTurn(requestFor, openingIdentity));
    const colorLut = { filePath: "/data/Looks/kadr-look-night.cube", strength: 0.7 } as ClipView["colorLut"];
    const view = projectView(7, videoClip({ colorLut }));
    backend.chooseReadyLook.mockResolvedValueOnce({ view, outcome: { createdClipIds: [], notices: [] } });
    const tool = new PictureTool(editor);
    tool.open("look");
    // The clip still shows no look when *None* is tapped.
    await Promise.all([tool.chooseLookTile("night"), tool.chooseLookTile("none")]);
    expect(backend.chooseReadyLook).toHaveBeenCalledWith(2, "night", 7);
    expect(editor.sent.map((sent) => sent.request)).toEqual([{ type: "removeClipLut", clipId: 2 }]);
  });

  it("is shown on the clip's own frame, for the project the sheet was opened on", async () => {
    const editor = standInEditor();
    const tool = new PictureTool(editor);
    const pictures = [{ width: 1, height: 1, pixels: new Uint8ClampedArray(4) }];
    backend.getLookTiles.mockResolvedValue(pictures);
    tool.open("look");
    tool.followLookTiles();
    await vi.waitFor(() => expect(tool.lookPictures).toBe(pictures));
    expect(backend.getLookTiles).toHaveBeenCalledWith(2, SECOND, 7);

    tool.forget();
    expect(tool.lookPictures).toBeNull();
  });

  it("comes from the file picker, and a closed picker changes nothing", async () => {
    const editor = standInEditor();
    const tool = new PictureTool(editor);
    tool.open("look");
    backend.pickLookFile.mockResolvedValueOnce(null);
    await tool.chooseLook();
    expect(backend.chooseClipLutFile).not.toHaveBeenCalled();
    expect(editor.notice).toBeNull();

    backend.pickLookFile.mockResolvedValueOnce("Warm.cube");
    const withLook = projectView(7, videoClip({ colorLut: { fileName: "Warm.cube" } as ClipView["colorLut"] }));
    backend.chooseClipLutFile.mockResolvedValueOnce({ view: withLook, outcome: { createdClipIds: [], notices: [] } });
    await tool.chooseLook();
    expect(backend.chooseClipLutFile).toHaveBeenLastCalledWith(2, "Warm.cube", 7);
    expect(editor.view).toBe(withLook);
    expect(editor.notice).toBe(translate("picture.lookAdded"));
  });
});

describe("the chroma key's eyedropper", () => {
  it("makes the colour read at the tapped source point the key colour", async () => {
    const editor = standInEditor();
    const tool = new PictureTool(editor);
    tool.open("key");
    tool.startPickingKeyColor();
    expect(tool.phase).toBe("pickingKey");
    backend.pickClipColor.mockResolvedValueOnce("#00B140");
    await tool.pickKeyColorAt(100, 200);
    expect(backend.pickClipColor).toHaveBeenCalledWith(2, SECOND, 100, 200);
    expect(tool.phase).toBe("sheet");
    expect(editor.sent.map((sent) => sent.request)).toEqual([{ type: "setClipChromaKey", clipId: 2, changes: { keyColor: "#00B140" } }]);
  });

  it("drops a colour, or its failure, that comes once the tool is on another clip or project", async () => {
    const editor = standInEditor();
    const tool = new PictureTool(editor);
    const pickedWhile = async (answer: Promise<string>, leave: () => void) => {
      tool.open("key");
      tool.startPickingKeyColor();
      backend.pickClipColor.mockReturnValueOnce(answer);
      const picking = tool.pickKeyColorAt(100, 200);
      leave();
      await picking;
    };
    const openOnAnotherClip = () => {
      tool.close();
      editor.selectedClipId = OTHER_CLIP;
      tool.open("key");
      expect(tool.clipId).toBe(OTHER_CLIP);
    };
    await pickedWhile(Promise.resolve("#00B140"), openOnAnotherClip);
    editor.selectedClipId = 2;
    await pickedWhile(Promise.reject(new Error("no such clip")), openOnAnotherClip);
    editor.selectedClipId = 2;
    await pickedWhile(Promise.resolve("#00B140"), () => {
      // The same clip number, in the project opened meanwhile.
      tool.forget();
      editor.view = editor.view && { ...editor.view, openingIdentity: editor.view.openingIdentity + 1 };
      tool.open("key");
      expect(tool.clipId).toBe(2);
    });
    expect(editor.sent).toEqual([]);
    expect(editor.failure).toBeNull();
  });
});

describe("the stabilisation", () => {
  it("shows its progress and the steadied view when it ends", async () => {
    const editor = standInEditor();
    const tool = new PictureTool(editor);
    tool.open("steady");
    let send: (event: StabilizationEvent) => void = () => {};
    backend.startClipStabilization.mockImplementationOnce(async (_clipId, _opening, onEvent) => {
      send = onEvent;
    });
    await tool.steady();
    expect(backend.startClipStabilization).toHaveBeenCalledWith(2, 7, expect.any(Function));
    send({ type: "progress", analysedFrameCount: 30, totalFrameCount: 150, elapsedSeconds: 1 });
    expect(tool.steadying).toEqual({ clipId: 2, analysedFrameCount: 30, totalFrameCount: 150 });

    const steadied = projectView();
    send({ type: "finished", view: steadied, clipId: 2, effectId: 9, isNew: true, zoomFactor: 1.08, unmeasuredFrameCount: 0 });
    expect(tool.steadying).toBeNull();
    expect(editor.accepted).toEqual([steadied]);
    expect(editor.notice).toBe(translate("picture.steadied", { percent: 8 }));
  });

  it("ignores what an analysis sends after the project was left", async () => {
    const editor = standInEditor();
    const tool = new PictureTool(editor);
    tool.open("steady");
    let send: (event: StabilizationEvent) => void = () => {};
    backend.startClipStabilization.mockImplementationOnce(async (_clipId, _opening, onEvent) => {
      send = onEvent;
    });
    await tool.steady();
    tool.forget();
    send({ type: "finished", view: projectView(), clipId: 2, effectId: 9, isNew: true, zoomFactor: 1.08, unmeasuredFrameCount: 0 });
    expect(editor.accepted).toEqual([]);
    expect(tool.steadying).toBeNull();
  });

  it("changes the clip's stabilisation through its effect", async () => {
    const editor = standInEditor();
    editor.view = projectView(7, videoClip({ stabilization: { effectId: 9 } as ClipView["stabilization"] }));
    const tool = new PictureTool(editor);
    tool.open("steady");
    await tool.setSmoothing(1.5);
    await tool.setSteadyEnabled(false);
    expect(editor.sent.map((sent) => sent.request)).toEqual([
      { type: "setStabilizationSettings", clipId: 2, effectId: 9, changes: { smoothingInSeconds: 1.5 } },
      { type: "setStabilizationEnabled", clipId: 2, effectId: 9, isEnabled: false },
    ]);
  });
});
