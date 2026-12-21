// The export sheet's choices (phase 9p, decision record 0152), with a
// stand-in editor and the back end mocked: what the phone can write is asked
// once, and *Export* starts what the sheet shows.

import { beforeEach, describe, expect, it, vi } from "vitest";

import type { ExportFormats, ProjectView } from "$desktop/api/types";
import { TICKS_PER_SECOND } from "$desktop/time/ticks";

import type { MobileExportChoices, MobileExportFormat } from "../api/editorBackend";

const backend = vi.hoisted(() => ({
  getExportFormats: vi.fn<() => Promise<ExportFormats>>(),
}));
vi.mock("../api/editorBackend", () => backend);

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
});
