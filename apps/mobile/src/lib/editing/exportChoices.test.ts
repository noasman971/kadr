// The export sheet's choices (decision record 0152): the sizes offered, the
// GIF's stretch, and the request each choice makes.

import { describe, expect, it } from "vitest";

import type { ExportFormats, ProjectView } from "$desktop/api/types";
import { TICKS_PER_SECOND } from "$desktop/time/ticks";

import {
  DEFAULT_EXPORT_SHEET_CHOICES,
  estimatedExportBytes,
  exportRequestOf,
  exportSizesOf,
  gifRangeAt,
  writesHevc,
} from "./exportChoices";

const SECOND = TICKS_PER_SECOND;

function projectView(durationSeconds = 10): ProjectView {
  return {
    openingIdentity: 7,
    durationTicks: durationSeconds * SECOND,
    settings: {
      canvasWidth: 1080,
      canvasHeight: 1920,
      frameRateNumerator: 30,
      frameRateDenominator: 1,
      audioSampleRate: 48_000,
      backgroundColor: "#000000FF",
    },
    tracks: [],
  } as unknown as ProjectView;
}

const WITH_HEVC: ExportFormats = {
  videoCodecs: [
    { codec: "h264", isAvailable: true, hasHardwareEncoder: true, unavailableReason: null },
    { codec: "hevc", isAvailable: true, hasHardwareEncoder: true, unavailableReason: null },
  ],
  soundFormats: [],
};
const WITHOUT_HEVC: ExportFormats = {
  videoCodecs: [
    { codec: "h264", isAvailable: true, hasHardwareEncoder: true, unavailableReason: null },
    { codec: "hevc", isAvailable: false, hasHardwareEncoder: false, unavailableReason: "no encoder" },
  ],
  soundFormats: [],
};

describe("export choices", () => {
  it("offers the project's size, then 480p to 4K in its shape", () => {
    const sizes = exportSizesOf({ width: 1080, height: 1920 });
    expect(sizes.map((choice) => choice.size)).toEqual([
      "project",
      "resolution480p",
      "resolution720p",
      "resolution1440p",
      "resolution2160p",
    ]);
    expect(sizes[2]?.picture).toEqual({ width: 720, height: 1280 });
  });

  it("offers HEVC only when the phone has an encoder for it", () => {
    expect(writesHevc(null)).toBe(false);
    expect(writesHevc(WITHOUT_HEVC)).toBe(false);
    expect(writesHevc(WITH_HEVC)).toBe(true);
  });

  it("asks for the chosen video, and H.264 when HEVC is not written", () => {
    const choices = { ...DEFAULT_EXPORT_SHEET_CHOICES, size: "resolution720p" as const, codec: "hevc" as const, megabitsPerSecond: 20 };
    expect(exportRequestOf(choices, projectView(), 0, WITH_HEVC)).toEqual({
      format: "mp4",
      choices: { size: "resolution720p", quality: "custom", customMegabitsPerSecond: 20, videoCodec: "hevc" },
    });
    expect(exportRequestOf({ ...choices, frameRate: "60" }, projectView(), 0, WITHOUT_HEVC)).toEqual({
      format: "mp4",
      choices: { size: "resolution720p", quality: "custom", customMegabitsPerSecond: 20, videoCodec: "h264", frameRate: "60" },
    });
  });

  it("asks for the sound alone, a GIF and the picture at the playhead", () => {
    const view = projectView();
    expect(exportRequestOf({ ...DEFAULT_EXPORT_SHEET_CHOICES, kind: "sound" }, view, 0, null)).toEqual({
      format: "mp3",
      choices: {},
    });
    expect(exportRequestOf({ ...DEFAULT_EXPORT_SHEET_CHOICES, kind: "gif", gifShorterSide: 480 }, view, 0, null)).toEqual({
      format: "gif",
      choices: { gifShorterSideInPixels: 480, gifFramesPerSecond: 15 },
    });
    expect(
      exportRequestOf({ ...DEFAULT_EXPORT_SHEET_CHOICES, kind: "picture", pictureFormat: "png" }, view, 3 * SECOND, null),
    ).toEqual({ format: "png", choices: { size: "project", pictureTimeTicks: 3 * SECOND } });
  });

  it("makes a GIF of a long timeline the minute from the playhead, ending at the end at most", () => {
    expect(gifRangeAt(60 * SECOND, 10 * SECOND)).toBeNull();
    expect(gifRangeAt(90 * SECOND, 10 * SECOND)).toEqual({ startTicks: 10 * SECOND, endTicks: 70 * SECOND });
    expect(gifRangeAt(90 * SECOND, 80 * SECOND)).toEqual({ startTicks: 30 * SECOND, endTicks: 90 * SECOND });
    const request = exportRequestOf({ ...DEFAULT_EXPORT_SHEET_CHOICES, kind: "gif" }, projectView(90), 0, null);
    expect(request.choices.gifRange).toEqual({ startTicks: 0, endTicks: 60 * SECOND });
  });

  it("estimates a video, a sound and a GIF, not a picture", () => {
    const view = projectView();
    const video = estimatedExportBytes(DEFAULT_EXPORT_SHEET_CHOICES, view, null) ?? 0;
    const smaller = estimatedExportBytes({ ...DEFAULT_EXPORT_SHEET_CHOICES, size: "resolution480p" }, view, null) ?? 0;
    expect(smaller).toBeLessThan(video);
    // 256 kbit/s for 10 s.
    expect(estimatedExportBytes({ ...DEFAULT_EXPORT_SHEET_CHOICES, kind: "sound" }, view, null)).toBe(320_000);
    expect(estimatedExportBytes({ ...DEFAULT_EXPORT_SHEET_CHOICES, kind: "gif" }, view, null)).toBeGreaterThan(0);
    expect(estimatedExportBytes({ ...DEFAULT_EXPORT_SHEET_CHOICES, kind: "picture" }, view, null)).toBeNull();
  });
});
