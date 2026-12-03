import { beforeEach, describe, expect, it, vi } from "vitest";

import type { ProjectView, StabilizationEvent } from "../api/types";

const backend = vi.hoisted(() => ({
  startClipStabilization: vi.fn<(clipId: number, onEvent: (event: StabilizationEvent) => void) => Promise<void>>(),
  cancelClipStabilization: vi.fn<() => Promise<void>>(),
  closeProject: vi.fn(() => Promise.resolve()),
}));
const toasts = vi.hoisted(() => ({ show: vi.fn() }));

vi.mock("../api/backend", () => ({ backend }));
vi.mock("./toasts.svelte", () => ({ toasts }));

const { editor } = await import("./editor.svelte");
const { stabilization } = await import("./stabilization.svelte");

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
    backend.startClipStabilization.mockImplementation((_clipId, onEvent) => {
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

  it("also forgets it when the project is closed", async () => {
    await stabilization.start(4);
    await editor.closeProject();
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
