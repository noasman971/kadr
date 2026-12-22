import { beforeEach, describe, expect, it, vi } from "vitest";

import type { ClipView, EditRequest, EditResponse, ProjectView } from "../api/types";

const backend = vi.hoisted(() => ({
  pickClipColor: vi.fn<(clipId: number, timeTicks: number, sourceX: number, sourceY: number) => Promise<string>>(),
  applyEdit: vi.fn<(request: EditRequest, openingIdentity: number | null) => Promise<EditResponse>>(),
}));
const toasts = vi.hoisted(() => ({ show: vi.fn() }));

vi.mock("../api/backend", () => ({ backend }));
vi.mock("./toasts.svelte", () => ({ toasts }));

const { editor } = await import("./editor.svelte");
const { keyColorPicker } = await import("./keyColorPicker.svelte");

const SECOND = 705_600_000;

function videoClip(id: number): ClipView {
  const property = { value: 1, keyframes: [] };
  return {
    id,
    trackId: 1,
    kind: "video",
    name: `clip ${id}`,
    startTicks: 0,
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
    soundFades: { fadeInTicks: 0, fadeOutTicks: 0 },
    volume: property,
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
    soundEffects: [],
    beats: null,
    chromaKey: null,
    sharpen: null,
    vignette: null,
    trackedBlurs: [],
    stabilization: null,
    textAnimations: null,
    effectCount: 0,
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

function project(openingIdentity = 1): ProjectView {
  return {
    openingIdentity,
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
    durationTicks: 10 * SECOND,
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
        clips: [videoClip(3)],
      },
    ],
    undoLabel: null,
    redoLabel: null,
  };
}

describe("the chroma key's eyedropper", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    keyColorPicker.cancel();
    editor.showProject(project());
    backend.applyEdit.mockImplementation(() =>
      Promise.resolve({ view: { ...project(), revision: 2 }, outcome: { createdClipIds: [], messages: [] } } as unknown as EditResponse),
    );
  });

  it("reads the colour where the user clicked and keys it out, in the clip's project", async () => {
    backend.pickClipColor.mockResolvedValue("#00B140");
    keyColorPicker.start(3, 1);
    expect(keyColorPicker.isActive).toBe(true);

    await keyColorPicker.pick(120.5, 80, 2 * SECOND);

    // One click, then the eyedropper is put away.
    expect(keyColorPicker.isActive).toBe(false);
    expect(backend.pickClipColor).toHaveBeenCalledWith(3, 2 * SECOND, 120.5, 80);
    expect(backend.applyEdit).toHaveBeenCalledWith(
      { type: "setClipChromaKey", clipId: 3, changes: { keyColor: "#00B140" } },
      1,
    );
  });

  it("changes nothing when the colour cannot be read, and says so", async () => {
    backend.pickClipColor.mockRejectedValue({ code: "previewFailed", details: "the point is outside the picture", fileName: null });
    keyColorPicker.start(3, 1);

    await keyColorPicker.pick(5000, 80, 0);

    expect(backend.applyEdit).not.toHaveBeenCalled();
    expect(toasts.show).toHaveBeenCalledWith(expect.objectContaining({ tone: "error" }));
  });

  it("is put away when the project is left, and never keys the next project's clip", async () => {
    keyColorPicker.start(3, 1);
    editor.showProject({ ...project(2), name: "other", filePath: "other.kadr" });
    expect(keyColorPicker.isActive).toBe(false);

    await keyColorPicker.pick(10, 10, 0);
    expect(backend.pickClipColor).not.toHaveBeenCalled();
    expect(backend.applyEdit).not.toHaveBeenCalled();
  });
});
