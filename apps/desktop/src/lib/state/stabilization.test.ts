import { beforeEach, describe, expect, it, vi } from "vitest";

import type { EditRequest, EditResponse, ProjectView, StabilizationEvent, StabilizationView } from "../api/types";

const backend = vi.hoisted(() => ({
  startClipStabilization:
    vi.fn<
      (clipId: number, openingIdentity: number | null, onEvent: (event: StabilizationEvent) => void) => Promise<void>
    >(),
  cancelClipStabilization: vi.fn<() => Promise<void>>(),
  finishSaving: vi.fn(() => Promise.resolve()),
  closeProject: vi.fn(() => Promise.resolve()),
  applyEdit: vi.fn<(request: EditRequest, openingIdentity: number | null) => Promise<EditResponse>>(),
  undo: vi.fn<(openingIdentity: number | null, revision: number | null) => Promise<ProjectView>>(),
}));
const toasts = vi.hoisted(() => ({ show: vi.fn() }));

vi.mock("../api/backend", () => ({ backend }));
vi.mock("./toasts.svelte", () => ({ toasts }));

import type { ToastAction } from "./toasts.svelte";

const { editor } = await import("./editor.svelte");
const { ClipStabilizationEdits, stabilization } = await import("./stabilization.svelte");

/** A project's view; the clips do not matter to the store. */
function projectView(openingIdentity: number, name: string): ProjectView {
  return {
    openingIdentity,
    revision: 1,
    name,
    filePath: `C:/${name}.kadr`,
    saveFailure: null,
    settings: { frameRateNumerator: 30, frameRateDenominator: 1 },
    adoptsFirstVideoFormat: false,
    durationTicks: 0,
    media: [],
    tracks: [],
    undoLabel: null,
    redoLabel: null,
  } as unknown as ProjectView;
}

describe("leaving the project during a stabilisation analysis", () => {
  let sendEvent: (event: StabilizationEvent) => void = () => undefined;

  beforeEach(() => {
    vi.clearAllMocks();
    editor.showProject(projectView(1, "first"));
    backend.startClipStabilization.mockImplementation((_clipId, _openingIdentity, onEvent) => {
      sendEvent = onEvent;
      return Promise.resolve();
    });
  });

  it("forgets the clip and ignores what the stopped analysis still sends", async () => {
    await stabilization.start(3);
    sendEvent({ type: "progress", analysedFrameCount: 40, totalFrameCount: 100, elapsedSeconds: 1 });
    expect(stabilization.clipId).toBe(3);
    expect(stabilization.percentDone).toBe(40);

    // Another project opens (from home, or by Claude); its clip 3 is another clip.
    editor.showProject(projectView(2, "other"));
    expect(stabilization.clipId).toBeNull();
    expect(stabilization.percentDone).toBe(0);

    // The back end stopped the analysis, which may still report progress, then
    // its end (cancelled, or refused as the project changed).
    sendEvent({ type: "progress", analysedFrameCount: 60, totalFrameCount: 100, elapsedSeconds: 2 });
    sendEvent({ type: "failed", code: "stabilizationProjectClosed", details: "the project was closed" });
    sendEvent({ type: "cancelled" });
    expect(stabilization.clipId).toBeNull();
    expect(stabilization.percentDone).toBe(0);
    expect(toasts.show).not.toHaveBeenCalled();

    // A clip of the project shown now can be stabilised, and its analysis is heard.
    await stabilization.start(3);
    expect(backend.startClipStabilization).toHaveBeenCalledTimes(2);
    sendEvent({ type: "cancelled" });
    expect(stabilization.clipId).toBeNull();
    expect(toasts.show).toHaveBeenCalledTimes(1);
  });

  it("names the project shown, for the back end to refuse it once Claude opened another", async () => {
    await stabilization.start(3);
    expect(backend.startClipStabilization).toHaveBeenCalledWith(3, 1, expect.any(Function));

    // Refused (projectChanged) before the window heard of the other project:
    // the clip is free again, and the refusal says why.
    sendEvent({ type: "cancelled" });
    backend.startClipStabilization.mockRejectedValueOnce({
      code: "projectChanged",
      details: "the change was made on another project than the one now open",
      fileName: null,
    });
    await stabilization.start(3);
    expect(backend.startClipStabilization).toHaveBeenLastCalledWith(3, 1, expect.any(Function));
    expect(stabilization.clipId).toBeNull();
    expect(toasts.show).toHaveBeenLastCalledWith(expect.objectContaining({ tone: "error" }));
  });

  it("also forgets it when the project is closed", async () => {
    await stabilization.start(4);
    await editor.closeProject(false);
    expect(stabilization.clipId).toBeNull();
    sendEvent({ type: "failed", code: "stabilizationProjectClosed", details: "the project was closed" });
    expect(toasts.show).not.toHaveBeenCalled();
  });

  it("ignores a refusal that arrives after the project was left", async () => {
    let refuse: (error: unknown) => void = () => undefined;
    backend.startClipStabilization.mockImplementationOnce(
      () =>
        new Promise<void>((_resolve, reject) => {
          refuse = reject;
        }),
    );
    const starting = stabilization.start(5);
    editor.showProject(projectView(2, "other"));
    refuse({ code: "stabilizationClipUnsuitable", details: "not a video", fileName: null });
    await starting;
    expect(stabilization.clipId).toBeNull();
    expect(toasts.show).not.toHaveBeenCalled();
  });
});

/** Lets every promise callback already due run. */
async function settle(): Promise<void> {
  for (let turn = 0; turn < 10; turn += 1) {
    await Promise.resolve();
  }
}

describe("the Undo of the 'Clip stabilised' notice", () => {
  let sendEvent: (event: StabilizationEvent) => void = () => undefined;

  /** The first project once clip 3 is stabilised: that step is on top at revision 2. */
  function steadiedView(): ProjectView {
    return { ...projectView(1, "first"), revision: 2, undoLabel: "stabilizeClip" };
  }

  /** Stabilises clip 3, and answers the notice's Undo. */
  async function stabiliseClip3(): Promise<ToastAction | undefined> {
    await stabilization.start(3);
    sendEvent({
      type: "finished",
      view: steadiedView(),
      clipId: 3,
      effectId: 8,
      isNew: true,
      zoomFactor: 1.06,
      unmeasuredFrameCount: 0,
    });
    return toasts.show.mock.calls.at(-1)?.[0].action;
  }

  beforeEach(() => {
    vi.clearAllMocks();
    editor.showProject(projectView(1, "first"));
    backend.startClipStabilization.mockImplementation((_clipId, _openingIdentity, onEvent) => {
      sendEvent = onEvent;
      return Promise.resolve();
    });
  });

  it("undoes the stabilisation, naming its step to the back end, while it is the last one", async () => {
    const action = await stabiliseClip3();
    expect(action?.isAvailable?.()).toBe(true);

    backend.undo.mockResolvedValueOnce({ ...projectView(1, "first"), revision: 3 });
    action?.run();
    await settle();
    expect(backend.undo).toHaveBeenCalledWith(1, 2);
  });

  it("hides once another step is on top, rather than undo that one", async () => {
    const action = await stabiliseClip3();
    // Claude (or the person) changes the project within the notice's 8 s.
    editor.acceptView({ ...steadiedView(), revision: 3, undoLabel: "Claude: Split clip 4" });
    expect(action?.isAvailable?.()).toBe(false);
  });

  it("hides once another project is shown, rather than undo its last step", async () => {
    const action = await stabiliseClip3();
    editor.showProject({ ...projectView(2, "other"), revision: 2, undoLabel: "Claude: Split clip 4" });
    expect(action?.isAvailable?.()).toBe(false);
  });
});

/** A stabilisation of `smoothingInSeconds`, effect `effectId`. */
function steadied(effectId: number, smoothingInSeconds: number): StabilizationView {
  return { effectId, isEnabled: true, smoothingInSeconds, zoomFactor: 1.06, coversClip: true, unmeasuredRanges: [] };
}

/** A project whose clip 4 is stabilised as `stabilization`. */
function projectWithClip4(openingIdentity: number, stabilization: StabilizationView): ProjectView {
  const view = projectView(openingIdentity, `project ${openingIdentity}`);
  view.tracks = [{ id: 1, clips: [{ id: 4, trackId: 1, stabilization }] }] as unknown as ProjectView["tracks"];
  return view;
}

describe("the stabilisation edits of an inspector", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    editor.showProject(projectWithClip4(1, steadied(8, 0.5)));
    backend.applyEdit.mockImplementation(() =>
      Promise.resolve({ view: projectWithClip4(1, steadied(8, 3)), outcome: { createdClipIds: [], notices: [] } }),
    );
  });

  it("go to the clip of the project the inspector was made on", async () => {
    const edits = new ClipStabilizationEdits(1, 4);
    await edits.setSmoothing(3);
    await edits.toggleEnabled();
    await edits.remove();
    expect(backend.applyEdit.mock.calls).toEqual([
      [{ type: "setStabilizationSettings", clipId: 4, effectId: 8, changes: { smoothingInSeconds: 3 } }, 1],
      [{ type: "setStabilizationEnabled", clipId: 4, effectId: 8, isEnabled: false }, 1],
      [{ type: "removeStabilization", clipId: 4, effectId: 8 }, 1],
    ]);
  });

  it("send nothing once Claude opened another project whose clip of the same id is stabilised", async () => {
    // A smoothing is typed on clip 4; Claude opens another project, and the
    // field sends its value as the inspector closes.
    const edits = new ClipStabilizationEdits(1, 4);
    editor.showProject(projectWithClip4(2, steadied(12, 1)));

    await edits.setSmoothing(3);
    await edits.toggleEnabled();
    await edits.remove();
    expect(edits.current()).toBeNull();
    expect(backend.applyEdit).not.toHaveBeenCalled();
  });
});
