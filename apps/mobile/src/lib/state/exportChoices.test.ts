// The export sheet's choices (phase 9p, decision record 0152), with a
// stand-in editor and the back end mocked: what the phone can write is asked
// once, and *Export* starts what the sheet shows.

import { beforeEach, describe, expect, it, vi } from "vitest";

import type { CopyChoices, CopyEstimate, ExportFormats, ProjectView } from "$desktop/api/types";
import { TICKS_PER_SECOND } from "$desktop/time/ticks";

import type { MobileExportChoices, MobileExportFormat } from "../api/editorBackend";

const backend = vi.hoisted(() => ({
  getExportFormats: vi.fn<() => Promise<ExportFormats>>(),
  getCopyEstimate: vi.fn<(openingIdentity: number | null, choices: CopyChoices) => Promise<CopyEstimate>>(),
}));
vi.mock("../api/editorBackend", () => backend);

import { bitRateStepsAround } from "../editing/exportChoices";
import { ExportChoicesTool } from "./exportChoices.svelte";

const SECOND = TICKS_PER_SECOND;

function projectView(width = 1080, height = 1920): ProjectView {
  return {
    openingIdentity: 7,
    durationTicks: 90 * SECOND,
    settings: {
      canvasWidth: width,
      canvasHeight: height,
      frameRateNumerator: 30,
      frameRateDenominator: 1,
      audioSampleRate: 48_000,
      backgroundColor: "#000000FF",
    },
    tracks: [],
  } as unknown as ProjectView;
}

function standInEditor() {
  const editor = {
    view: projectView() as ProjectView | null,
    playheadTicks: 20 * SECOND,
    hasSound: true,
    started: [] as Array<{ format: MobileExportFormat; choices: MobileExportChoices }>,
    async startExport(format: MobileExportFormat, choices: MobileExportChoices) {
      editor.started.push({ format, choices });
    },
  };
  return editor;
}

beforeEach(() => {
  vi.clearAllMocks();
});

describe("the export sheet's choices", () => {
  it("asks once what the phone writes, and offers HEVC only then", async () => {
    backend.getExportFormats.mockResolvedValue({
      videoCodecs: [{ codec: "hevc", isAvailable: true, hasHardwareEncoder: true, unavailableReason: null }],
      soundFormats: [],
    });
    const tool = new ExportChoicesTool(standInEditor());
    expect(tool.offersHevc).toBe(false);
    await tool.loadFormats();
    await tool.loadFormats();
    expect(backend.getExportFormats).toHaveBeenCalledTimes(1);
    expect(tool.offersHevc).toBe(true);
  });

  it("asks again after a failure, without offering HEVC meanwhile", async () => {
    backend.getExportFormats.mockRejectedValueOnce(new Error("no answer"));
    const tool = new ExportChoicesTool(standInEditor());
    await tool.loadFormats();
    expect(tool.offersHevc).toBe(false);
    backend.getExportFormats.mockResolvedValue({ videoCodecs: [], soundFormats: [] });
    await tool.loadFormats();
    expect(backend.getExportFormats).toHaveBeenCalledTimes(2);
  });

  it("starts the export the sheet shows: a GIF of the minute from the playhead", async () => {
    const editor = standInEditor();
    const tool = new ExportChoicesTool(editor);
    tool.choose({ kind: "gif", gifFramesPerSecond: 10 });
    expect(tool.gifIsShortened).toBe(true);
    await tool.start();
    expect(editor.started).toEqual([
      {
        format: "gif",
        choices: {
          gifShorterSideInPixels: 320,
          gifFramesPerSecond: 10,
          gifRange: { startTicks: 20 * SECOND, endTicks: 80 * SECOND },
        },
      },
    ]);
  });

  it("has steps in order, with the project's own frame rate and the recommended bit rate at their rank", () => {
    const editor = standInEditor();
    const tool = new ExportChoicesTool(editor);
    expect(tool.sizeSteps.map(({ picture }) => picture.width)).toEqual([480, 720, 1080, 1440, 2160]);
    expect(tool.frameRateSteps.map(({ choice }) => choice)).toEqual(["24", "25", null, "50", "60"]);
    editor.view!.settings.frameRateNumerator = 30_000;
    editor.view!.settings.frameRateDenominator = 1001;
    expect(tool.frameRateSteps.map(({ choice }) => choice)).toEqual(["24", "25", null, "30", "50", "60"]);
    expect(bitRateStepsAround(6.2)).toEqual([5, null, 10, 20, 50, 100]);
    expect(bitRateStepsAround(120)).toEqual([5, 10, 20, 50, 100, null]);
  });

  it("sends the recommended quality, or the bit rate chosen", async () => {
    const editor = standInEditor();
    const tool = new ExportChoicesTool(editor);
    tool.choose({ size: "resolution720p" });
    expect(tool.sizeName).toBe("720p");
    const recommended = tool.estimatedBytes!;
    await tool.start();
    tool.choose({ megabitsPerSecond: 20 });
    await tool.start();
    expect(editor.started.map(({ choices }) => [choices.quality, choices.customMegabitsPerSecond])).toEqual([
      ["recommended", undefined],
      ["custom", 20],
    ]);
    expect(tool.estimatedBytes!).toBeGreaterThan(recommended);
  });

  it("goes back to the project's size when the new shape does not offer the one chosen", () => {
    const editor = standInEditor();
    const tool = new ExportChoicesTool(editor);
    tool.choose({ size: "resolution720p" });
    tool.viewChanged();
    expect(tool.choices.size).toBe("resolution720p");
    // A 720p project offers no 720p besides its own size.
    editor.view = projectView(720, 1280);
    tool.viewChanged();
    expect(tool.choices.size).toBe("project");
  });

  it("goes back to the project's frame rate when the one chosen is no step of its slider any more", () => {
    const editor = standInEditor();
    editor.view!.settings.frameRateNumerator = 24;
    const tool = new ExportChoicesTool(editor);
    tool.choose({ frameRate: "30" });
    tool.viewChanged();
    expect(tool.choices.frameRate).toBe("30");
    // In a project at 30 frames per second, 30 is the project's own step.
    editor.view = projectView();
    tool.viewChanged();
    expect(tool.choices.frameRate).toBeNull();
    expect(tool.frameRateSteps.some((step) => step.choice === tool.choices.frameRate)).toBe(true);
  });

  it("goes back to the video when the project opened has no sound to export alone", () => {
    const editor = standInEditor();
    const tool = new ExportChoicesTool(editor);
    tool.choose({ kind: "sound" });
    tool.viewChanged();
    expect(tool.choices.kind).toBe("sound");
    editor.hasSound = false;
    tool.viewChanged();
    expect(tool.choices.kind).toBe("video");
  });
});

describe("copying what is not edited", () => {
  const ESTIMATE: CopyEstimate = {
    videoCodec: "hevc",
    copiedSeconds: 45,
    copiedSizeInBytes: 90_000_000,
    durationSeconds: 90,
    mainReason: "edited",
  };

  it("asks nothing until it is wanted, then what the chosen size and frame rate allow", async () => {
    backend.getCopyEstimate.mockResolvedValue(ESTIMATE);
    const editor = standInEditor();
    const tool = new ExportChoicesTool(editor);
    await tool.askForCopyEstimate();
    expect(backend.getCopyEstimate).not.toHaveBeenCalled();

    const encodedBytes = tool.estimatedBytes ?? 0;
    tool.choose({ copiesUnchangedParts: true, size: "resolution720p", frameRate: "60" });
    await tool.askForCopyEstimate();
    expect(backend.getCopyEstimate).toHaveBeenCalledWith(7, {
      size: "resolution720p",
      frameRate: "60",
      videoCodec: "h264",
    });
    expect(tool.copies).toEqual(ESTIMATE);
    expect(tool.estimatedBytes).toBeGreaterThan(90_000_000);
    expect(encodedBytes).toBeGreaterThan(0);

    await tool.start();
    expect(editor.started[0]?.choices.copiesUnchangedParts).toBe(true);
  });

  it("keeps the answer to the last question only", async () => {
    const answers: Array<(estimate: CopyEstimate) => void> = [];
    backend.getCopyEstimate.mockImplementation(() => new Promise((answer) => answers.push(answer)));
    const tool = new ExportChoicesTool(standInEditor());
    tool.choose({ copiesUnchangedParts: true });
    const first = tool.askForCopyEstimate();
    tool.choose({ size: "resolution480p" });
    const second = tool.askForCopyEstimate();
    answers[1]?.({ ...ESTIMATE, videoCodec: null, mainReason: "pictureSize" });
    await second;
    answers[0]?.(ESTIMATE);
    await first;
    expect(tool.copyAnswer).toMatchObject({ mainReason: "pictureSize" });
    expect(tool.copies).toBeNull();
  });

  it("exports all the same when the question fails", async () => {
    backend.getCopyEstimate.mockRejectedValue(new Error("no answer"));
    const tool = new ExportChoicesTool(standInEditor());
    tool.choose({ copiesUnchangedParts: true });
    await tool.askForCopyEstimate();
    expect(tool.copyAnswer).toBe("unknown");
    expect(tool.estimatedBytes).not.toBeNull();
  });

  it("never announces a bit rate lighter than the pictures copied", async () => {
    backend.getCopyEstimate.mockResolvedValue(ESTIMATE);
    const tool = new ExportChoicesTool(standInEditor());
    const alone = tool.recommendedMegabits;
    tool.choose({ copiesUnchangedParts: true });
    await tool.askForCopyEstimate();
    expect(alone).toBeLessThan(16);
    expect(tool.recommendedMegabits).toBe(16);
    tool.choose({ megabitsPerSecond: 5 });
    expect(tool.writtenMegabits).toBe(16);
    tool.choose({ megabitsPerSecond: 50 });
    expect(tool.writtenMegabits).toBe(50);
  });
});
