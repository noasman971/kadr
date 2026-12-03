import { beforeEach, describe, expect, it, vi } from "vitest";

import type { ClipOverlay, ClipView, ProjectView, TrackedBlurView, TrackingEvent } from "../api/types";

const backend = vi.hoisted(() => ({
  startRegionTracking:
    vi.fn<
      (
        clipId: number,
        timeTicks: number,
        region: unknown,
        shape: unknown,
        effectId: number | null,
        openingIdentity: number | null,
        onEvent: (event: TrackingEvent) => void,
      ) => Promise<{ clipId: number }>
    >(),
}));
const toasts = vi.hoisted(() => ({ show: vi.fn() }));

vi.mock("../api/backend", () => ({ backend }));
vi.mock("./toasts.svelte", () => ({ toasts }));
vi.mock("./playback.svelte", () => ({ playback: { pause: vi.fn() } }));

const { editor } = await import("./editor.svelte");
const { blurTool } = await import("./blurTool.svelte");

const SECOND = 705_600_000;

const BLUR: TrackedBlurView = {
  effectId: 5,
  isEnabled: true,
  settings: { style: "blur", strength: 30, maskColor: "#000000", shape: "ellipse", marginInPercent: 20 },
  correctionCount: 0,
  unsureRanges: [],
};

function videoClip(id: number, startSeconds: number, trackedBlurs: TrackedBlurView[]): ClipView {
  const property = { value: 1, keyframes: [] };
  return {
    id,
    trackId: 1,
    kind: "video",
    name: `clip ${id}`,
    startTicks: startSeconds * SECOND,
    durationTicks: 10 * SECOND,
    mediaId: 1,
    sourceStartTicks: 0,
    sourceEndTicks: 10 * SECOND,
    sourceDurationTicks: 10 * SECOND,
    speed: 1,
    hasPicture: true,
    hasSound: false,
    volume: property,
    opacity: property,
    positionX: { value: 0, keyframes: [] },
    positionY: { value: 0, keyframes: [] },
    scale: property,
    rotation: { value: 0, keyframes: [] },
    crop: { left: 0, top: 0, right: 0, bottom: 0 },
    text: null,
    cueText: null,
    colorAdjustment: null,
    colorLut: null,
    trackedBlurs,
    stabilization: null,
    effectCount: trackedBlurs.length,
    transitions: {
      canHaveTransitions: false,
      entry: null,
      exit: null,
      previousClipId: null,
      nextClipId: null,
      heldFrameTicks: 0,
    },
  };
}

/** Clip 1 (0–10 s) already has a blur; clip 2 (10–20 s) has none. */
function project(): ProjectView {
  return {
    openingIdentity: 1,
    revision: 1,
    name: "p",
    filePath: "p.kadr",
    saveFailure: null,
    settings: {
      canvasWidth: 1920,
      canvasHeight: 1080,
      frameRateNumerator: 30,
      frameRateDenominator: 1,
      audioSampleRate: 48_000,
      backgroundColor: "#000000FF",
    },
    adoptsFirstVideoFormat: false,
    durationTicks: 20 * SECOND,
    media: [],
    tracks: [
      {
        id: 1,
        kind: "video",
        name: "Video 1",
        isMuted: false,
        isHidden: false,
        subtitleStyle: null,
        clips: [videoClip(1, 0, [BLUR]), videoClip(2, 10, [])],
      },
    ],
    undoLabel: null,
    redoLabel: null,
  };
}

/** What the preview fetched for clip `clipId` under the playhead. */
function overlayOf(clipId: number): ClipOverlay {
  return {
    clipId,
    sourceWidth: 1920,
    sourceHeight: 1080,
    sourceTimeTicks: 0,
    sourceToCanvas: [1, 0, 0, 1, 0, 0],
    visibleSource: [0, 0, 1920, 1080],
    minimumRegionSide: 24,
    blurBoxes: [],
  };
}

const FACE = { left: 800, top: 300, width: 200, height: 260 };

describe("starting the blur tool", () => {
  beforeEach(() => {
    blurTool.cancel();
    editor.showProject(project());
    blurTool.overlay = null;
  });

  it("keeps the overlay the preview already has for the selected clip it starts on", () => {
    // Clip 1 is selected after its first blur: the preview shows its boxes, and
    // starting the tool on it changes nothing the preview would fetch again for.
    editor.selectedClipIds = [1];
    blurTool.overlay = overlayOf(1);

    blurTool.start();
    expect(blurTool.phase).toBe("drawing");
    expect(blurTool.clipId).toBe(1);
    expect(blurTool.overlay).toEqual(overlayOf(1));

    // So a box around a second face can be followed.
    blurTool.setRegion(FACE);
    expect(blurTool.isRegionLargeEnough).toBe(true);
  });

  it("drops the overlay of another clip, for the preview to fetch the right one", () => {
    editor.selectedClipIds = [1];
    blurTool.overlay = overlayOf(1);
    editor.seek(15 * SECOND);

    blurTool.start();
    expect(blurTool.clipId).toBe(2);
    expect(blurTool.overlay).toBeNull();
  });
});

describe("leaving the project during an analysis", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    blurTool.cancel();
    editor.showProject(project());
  });

  it("closes the tool and ignores what the stopped analysis still sends", async () => {
    let sendEvent: (event: TrackingEvent) => void = () => undefined;
    backend.startRegionTracking.mockImplementation((clipId, _time, _region, _shape, _effect, _opening, onEvent) => {
      sendEvent = onEvent;
      return Promise.resolve({ clipId });
    });
    editor.seek(15 * SECOND);
    blurTool.start();
    blurTool.overlay = overlayOf(2);
    blurTool.setRegion(FACE);
    await blurTool.confirm();
    expect(blurTool.phase).toBe("tracking");

    // Another project opens (from home, or by Claude); its clip 2 is another clip.
    editor.showProject({ ...project(), openingIdentity: 2, name: "other", filePath: "other.kadr" });
    expect(blurTool.phase).toBe("off");
    expect(blurTool.clipId).toBeNull();
    expect(blurTool.region).toBeNull();

    // The back end stopped the analysis, which may still end in a failure.
    sendEvent({ type: "failed", code: "trackingProjectClosed", details: "the project was closed" });
    expect(blurTool.phase).toBe("off");
    expect(blurTool.clipId).toBeNull();
    expect(toasts.show).not.toHaveBeenCalled();
    expect(editor.view?.name).toBe("other");
  });

  it("names the project the box was drawn on, for the back end to refuse it once Claude opened another", async () => {
    backend.startRegionTracking.mockImplementation((clipId) => Promise.resolve({ clipId }));
    editor.seek(15 * SECOND);
    blurTool.start();
    blurTool.overlay = overlayOf(2);
    blurTool.setRegion(FACE);
    await blurTool.confirm();
    expect(backend.startRegionTracking).toHaveBeenCalledWith(
      2,
      15 * SECOND,
      FACE,
      expect.anything(),
      null,
      1,
      expect.any(Function),
    );
  });
});
