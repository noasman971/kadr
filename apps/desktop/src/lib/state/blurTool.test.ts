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
  undo: vi.fn<(openingIdentity: number | null, revision: number | null) => Promise<ProjectView>>(),
}));
const toasts = vi.hoisted(() => ({ show: vi.fn() }));

vi.mock("../api/backend", () => ({ backend }));
vi.mock("./toasts.svelte", () => ({ toasts }));
vi.mock("./playback.svelte", () => ({ playback: { pause: vi.fn() } }));

import type { ToastAction } from "./toasts.svelte";

const { editor } = await import("./editor.svelte");
const { blurTool } = await import("./blurTool.svelte");

const SECOND = 705_600_000;

const BLUR: TrackedBlurView = {
  effectId: 5,
  isEnabled: true,
  settings: { style: "blur", strength: 30, maskColor: "#000000", shape: "ellipse", marginInPercent: 20 },
  correctionCount: 0,
  handPlacedBoxes: [],
  offRanges: [],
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
    direction: "forward",
    speedCurve: null,
    sourceTimeMap: null,
    keepsPitch: true,
    hasPicture: true,
    hasSound: false,
    volume: property,
    soundFades: { fadeInTicks: 0, fadeOutTicks: 0 },
    soundEffects: [],
    beats: null,
    opacity: property,
    positionX: { value: 0, keyframes: [] },
    positionY: { value: 0, keyframes: [] },
    scale: property,
    rotation: { value: 0, keyframes: [] },
    crop: { left: 0, top: 0, right: 0, bottom: 0 },
    isFlippedHorizontally: false,
    isFlippedVertically: false,
    text: null,
    cueText: null,
    colorAdjustment: null,
    colorLut: null,
    blendMode: "normal",
    backgroundFill: null,
    chromaKey: null,
    sharpen: null,
    vignette: null,
    trackedBlurs,
    stabilization: null,
    textAnimations: null,
    effectCount: trackedBlurs.length,
    transitions: {
      canHaveTransitions: false,
      entry: null,
      exit: null,
      previousClipId: null,
      nextClipId: null,
      heldFrameTicks: 0,
      handleTicks: null,
      borrowedTicks: 0,
      longestTransitionTicks: { start: 0, end: 0 },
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
        hasSound: false,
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
    restingBounds: [0, 0, 1920, 1080],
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

/** Lets every promise callback already due run. */
async function settle(): Promise<void> {
  for (let turn = 0; turn < 10; turn += 1) {
    await Promise.resolve();
  }
}

describe("the Undo of the 'Face blurred' notice", () => {
  /** The project once clip 2 is blurred: that step is on top at revision 2. */
  function blurredView(): ProjectView {
    return { ...project(), revision: 2, undoLabel: "blurRegion" };
  }

  /** Blurs a face on clip 2, and answers the notice's Undo. */
  async function blurClip2(): Promise<ToastAction | undefined> {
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
    sendEvent({
      type: "finished",
      view: blurredView(),
      clipId: 2,
      effectId: 9,
      isCorrection: false,
      uncertainRangeCount: 0,
      lostRangeCount: 0,
    });
    return toasts.show.mock.calls.at(-1)?.[0].action;
  }

  beforeEach(() => {
    vi.clearAllMocks();
    blurTool.cancel();
    editor.showProject(project());
  });

  it("undoes the blur, naming its step to the back end, while it is the last one", async () => {
    const action = await blurClip2();
    expect(action?.isAvailable?.()).toBe(true);

    backend.undo.mockResolvedValueOnce({ ...project(), revision: 3 });
    action?.run();
    await settle();
    expect(backend.undo).toHaveBeenCalledWith(1, 2);
  });

  it("hides once another step is on top, or another project is shown", async () => {
    const action = await blurClip2();
    // Claude changes the project within the notice's 8 s.
    editor.acceptView({ ...blurredView(), revision: 3, undoLabel: "Claude: Split clip 1" });
    expect(action?.isAvailable?.()).toBe(false);

    editor.showProject({ ...blurredView(), openingIdentity: 2, name: "other", filePath: "other.kadr" });
    expect(action?.isAvailable?.()).toBe(false);
  });
});
