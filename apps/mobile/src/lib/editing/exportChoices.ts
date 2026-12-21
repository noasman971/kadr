// The export sheet's choices (decision record 0152): what is exported (the
// video, its sound alone, a GIF or the picture at the playhead), at which
// resolution, frame rate and quality, and the request they make. The sizes,
// GIF choices and estimates are the desktop's (`$desktop/export/exportSizes`):
// the back end owns the real ones and checks the whole export before it starts.

import type { ExportFormats, ExportSize, ExportVideoCodec, FrameRateChoice, ProjectView } from "$desktop/api/types";
import { FRAME_RATE_CHOICES } from "$desktop/components/editor/projectShapes";
import {
  DEFAULT_GIF_FRAME_RATE,
  DEFAULT_GIF_SHORTER_SIDE,
  MAXIMUM_GIF_SECONDS,
  estimatedFileSizeInBytes,
  estimatedGifSizeInBytes,
  estimatedSoundFileSizeInBytes,
  exportChoicesFor,
  gifPictureSize,
  pictureSizeOf,
  type ExportChoice,
  type PictureSize,
} from "$desktop/export/exportSizes";
import { TICKS_PER_SECOND } from "$desktop/time/ticks";

import type { MobileExportChoices, MobileExportFormat } from "../api/editorBackend";

/** What the sheet exports. */
export type ExportKind = "video" | "sound" | "gif" | "picture";

/** A still picture's file: lossless, or compressed. */
export type PictureFormat = "png" | "jpeg";

/** The qualities the phone offers: no bit rate typed by hand, no draft. */
export type MobileExportQuality = "smaller" | "recommended" | "higher";

export const MOBILE_EXPORT_QUALITIES: readonly MobileExportQuality[] = ["smaller", "recommended", "higher"];

/** The frame rates the sheet offers besides the project's own. */
export const EXPORT_FRAME_RATES: readonly FrameRateChoice[] = ["24", "25", "30", "50", "60"];

/** What the sheet has chosen. */
export interface ExportSheetChoices {
  kind: ExportKind;
  /** A video's or a picture's size. */
  size: ExportSize;
  /** A video's frames per second; `null` for the project's. */
  frameRate: FrameRateChoice | null;
  quality: MobileExportQuality;
  codec: ExportVideoCodec;
  gifShorterSide: number;
  gifFramesPerSecond: number;
  pictureFormat: PictureFormat;
}

export const DEFAULT_EXPORT_SHEET_CHOICES: ExportSheetChoices = {
  kind: "video",
  size: "project",
  frameRate: null,
  quality: "recommended",
  codec: "h264",
  gifShorterSide: DEFAULT_GIF_SHORTER_SIDE,
  gifFramesPerSecond: DEFAULT_GIF_FRAME_RATE,
  pictureFormat: "jpeg",
};

/** The canvas of `view`. */
export function canvasOf(view: ProjectView): PictureSize {
  return { width: view.settings.canvasWidth, height: view.settings.canvasHeight };
}

/**
 * The sizes offered for a project of `canvas`: its own, then 480p to 4K in
 * its shape (not its own size twice, none past the encoders' limit).
 */
export function exportSizesOf(canvas: PictureSize): ExportChoice[] {
  return exportChoicesFor(canvas).projectShape;
}

/** Whether the phone writes HEVC (an encoder answered when it was started). */
export function writesHevc(formats: ExportFormats | null): boolean {
  return formats?.videoCodecs.some((codec) => codec.codec === "hevc" && codec.isAvailable) ?? false;
}

/** The frames per second of `choice`, or the project's. */
export function framesPerSecondOf(choice: FrameRateChoice | null, view: ProjectView): number {
  const found = FRAME_RATE_CHOICES.find((entry) => entry.choice === choice);
  return found
    ? found.numerator / found.denominator
    : view.settings.frameRateNumerator / view.settings.frameRateDenominator;
}

/**
 * The stretch a GIF shows: the whole timeline when it lasts a minute at most
 * (`null`), else the minute from the playhead, moved back to end with the
 * timeline.
 */
export function gifRangeAt(durationTicks: number, playheadTicks: number): { startTicks: number; endTicks: number } | null {
  const longest = MAXIMUM_GIF_SECONDS * TICKS_PER_SECOND;
  if (durationTicks <= longest) {
    return null;
  }
  const startTicks = Math.max(0, Math.min(playheadTicks, durationTicks - longest));
  return { startTicks, endTicks: startTicks + longest };
}

/** The export's file and the back end's choices. */
export function exportRequestOf(
  choices: ExportSheetChoices,
  view: ProjectView,
  playheadTicks: number,
  formats: ExportFormats | null,
): { format: MobileExportFormat; choices: MobileExportChoices } {
  switch (choices.kind) {
    case "sound":
      return { format: "mp3", choices: {} };
    case "gif": {
      const range = gifRangeAt(view.durationTicks, playheadTicks);
      return {
        format: "gif",
        choices: {
          gifShorterSideInPixels: choices.gifShorterSide,
          gifFramesPerSecond: choices.gifFramesPerSecond,
          ...(range ? { gifRange: range } : {}),
        },
      };
    }
    case "picture":
      return { format: choices.pictureFormat, choices: { size: choices.size, pictureTimeTicks: playheadTicks } };
    case "video":
      return {
        format: "mp4",
        choices: {
          size: choices.size,
          quality: choices.quality,
          // A codec the phone does not write falls back to H.264.
          videoCodec: choices.codec === "hevc" && writesHevc(formats) ? "hevc" : "h264",
          ...(choices.frameRate ? { frameRate: choices.frameRate } : {}),
        },
      };
  }
}

/** About how many bytes the export weighs: `null` for a picture, rough for a GIF. */
export function estimatedExportBytes(choices: ExportSheetChoices, view: ProjectView, formats: ExportFormats | null): number | null {
  const seconds = view.durationTicks / TICKS_PER_SECOND;
  const canvas = canvasOf(view);
  switch (choices.kind) {
    case "video":
      return estimatedFileSizeInBytes(pictureSizeOf(choices.size, canvas), framesPerSecondOf(choices.frameRate, view), seconds, {
        codec: choices.codec === "hevc" && writesHevc(formats) ? "hevc" : "h264",
        quality: choices.quality,
        customMegabitsPerSecond: 0,
      });
    case "sound":
      return estimatedSoundFileSizeInBytes("mp3", seconds, view.settings.audioSampleRate);
    case "gif":
      return estimatedGifSizeInBytes(
        gifPictureSize(canvas, choices.gifShorterSide),
        choices.gifFramesPerSecond,
        Math.min(seconds, MAXIMUM_GIF_SECONDS),
      );
    case "picture":
      return null;
  }
}
