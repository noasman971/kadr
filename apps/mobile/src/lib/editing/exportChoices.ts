// The export sheet's choices (decision record 0152): what is exported (the
// video, its sound alone, a GIF or the picture at the playhead), at which
// resolution, frame rate and quality, and the request they make. The sizes,
// GIF choices and estimates are the desktop's (`$desktop/export/exportSizes`):
// the back end owns the real ones and checks the whole export before it starts.

import type { CopyEstimate, ExportFormats, ExportSize, ExportVideoCodec, FrameRateChoice, ProjectView } from "$desktop/api/types";
import { FRAME_RATE_CHOICES } from "$desktop/components/editor/projectShapes";
import { copiedMegabitsPerSecond, estimatedBytesWithCopies } from "$desktop/export/copying";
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
  videoBitsPerSecond,
  type ExportChoice,
  type PictureSize,
} from "$desktop/export/exportSizes";
import { TICKS_PER_SECOND } from "$desktop/time/ticks";

import type { MobileExportChoices, MobileExportFormat } from "../api/editorBackend";

/** What the sheet exports. */
export type ExportKind = "video" | "sound" | "gif" | "picture";

/** A still picture's file: lossless, or compressed. */
export type PictureFormat = "png" | "jpeg";

/** The bit rates the sheet offers besides the recommended one, in megabits per second. */
export const BIT_RATES: readonly number[] = [5, 10, 20, 50, 100];

/** The frame rates the sheet offers, besides the project's own when it is another. */
export const EXPORT_FRAME_RATES: readonly FrameRateChoice[] = ["24", "25", "30", "50", "60"];

/** What the sheet has chosen. */
export interface ExportSheetChoices {
  kind: ExportKind;
  /** A video's or a picture's size. */
  size: ExportSize;
  /** A video's frames per second; `null` for the project's. */
  frameRate: FrameRateChoice | null;
  /** A video's bit rate; `null` for the recommended one. */
  megabitsPerSecond: number | null;
  codec: ExportVideoCodec;
  /** Copy the parts of the videos that nothing changes (decision record 0160). */
  copiesUnchangedParts: boolean;
  gifShorterSide: number;
  gifFramesPerSecond: number;
  pictureFormat: PictureFormat;
}

export const DEFAULT_EXPORT_SHEET_CHOICES: ExportSheetChoices = {
  kind: "video",
  size: "project",
  frameRate: null,
  megabitsPerSecond: null,
  codec: "h264",
  copiesUnchangedParts: false,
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

/** How people name a size: "1080p", "2K", "4K", by its shorter side. */
export function resolutionNameOf(picture: PictureSize): string {
  const shorterSide = Math.min(picture.width, picture.height);
  return shorterSide === 2160 ? "4K" : shorterSide === 1440 ? "2K" : `${shorterSide}p`;
}

/** The sizes from the smallest to the largest: the steps of the resolution's slider. */
export function sizeStepsOf(canvas: PictureSize): ExportChoice[] {
  const shorterSide = ({ picture }: ExportChoice) => Math.min(picture.width, picture.height);
  return exportSizesOf(canvas).sort((first, second) => shorterSide(first) - shorterSide(second));
}

/**
 * The steps of the frame rate's slider, slowest first: the usual ones, and the
 * project's own (`null`) in its place.
 */
export function frameRateStepsOf(view: ProjectView): Array<{ choice: FrameRateChoice | null; framesPerSecond: number }> {
  const own = framesPerSecondOf(null, view);
  return [
    { choice: null, framesPerSecond: own },
    ...EXPORT_FRAME_RATES.map((choice) => ({ choice, framesPerSecond: framesPerSecondOf(choice, view) })).filter(
      ({ framesPerSecond }) => framesPerSecond !== own,
    ),
  ].sort((first, second) => first.framesPerSecond - second.framesPerSecond);
}

/** The steps of the bit rate's slider: the recommended one (`null`) stands where its value does. */
export function bitRateStepsAround(recommended: number): Array<number | null> {
  const lower = BIT_RATES.filter((rate) => rate < recommended);
  return [...lower, null, ...BIT_RATES.slice(lower.length)];
}

/** The bit rate Kadr recommends for what is chosen, in megabits per second. */
export function recommendedMegabitsPerSecond(
  choices: ExportSheetChoices,
  view: ProjectView,
  formats: ExportFormats | null,
  copies: CopyEstimate | null = null,
): number {
  const recommended =
    videoBitsPerSecond(pictureSizeOf(choices.size, canvasOf(view)), framesPerSecondOf(choices.frameRate, view), {
      codec: copies?.videoCodec ?? codecOf(choices, formats),
      quality: "recommended",
      customMegabitsPerSecond: 0,
    }) / 1_000_000;
  return Math.max(recommended, copies ? (copiedMegabitsPerSecond(copies) ?? 0) : 0);
}

/** Whether the phone writes HEVC (an encoder answered when it was started). */
export function writesHevc(formats: ExportFormats | null): boolean {
  return formats?.videoCodecs.some((codec) => codec.codec === "hevc" && codec.isAvailable) ?? false;
}

/** The codec the export takes: one the phone does not write falls back to H.264. */
export function codecOf(choices: ExportSheetChoices, formats: ExportFormats | null): ExportVideoCodec {
  return choices.codec === "hevc" && writesHevc(formats) ? "hevc" : "h264";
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
          ...(choices.megabitsPerSecond === null
            ? { quality: "recommended" as const }
            : { quality: "custom" as const, customMegabitsPerSecond: choices.megabitsPerSecond }),
          videoCodec: codecOf(choices, formats),
          ...(choices.frameRate ? { frameRate: choices.frameRate } : {}),
          ...(choices.copiesUnchangedParts ? { copiesUnchangedParts: true } : {}),
        },
      };
  }
}

/**
 * About how many bytes the export weighs, with what `copies` says is copied: `null` for a
 * picture or when it cannot be told, rough for a GIF.
 */
export function estimatedExportBytes(
  choices: ExportSheetChoices,
  view: ProjectView,
  formats: ExportFormats | null,
  copies: CopyEstimate | null = null,
): number | null {
  const seconds = view.durationTicks / TICKS_PER_SECOND;
  const canvas = canvasOf(view);
  switch (choices.kind) {
    case "video": {
      const encodedBytes = estimatedFileSizeInBytes(
        pictureSizeOf(choices.size, canvas),
        framesPerSecondOf(choices.frameRate, view),
        seconds,
        {
          codec: copies?.videoCodec ?? codecOf(choices, formats),
          quality: choices.megabitsPerSecond === null ? "recommended" : "custom",
          customMegabitsPerSecond: choices.megabitsPerSecond ?? 0,
        },
      );
      return copies ? estimatedBytesWithCopies(copies, encodedBytes) : encodedBytes;
    }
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
