// The export presets as the dialog shows them, their shapes, and an estimate of
// the file size. The back end owns the real sizes (`kadr_engine::export_presets`);
// these mirror them for display, the rounding and the shape rule included
// (decision 0080).

import type { ExportSize } from "../api/types";

export interface PictureSize {
  width: number;
  height: number;
}

export type Shape = "horizontal" | "vertical" | "square";

/** The sizes that keep the project's shape, by the length of their shorter side. */
export type ResolutionSize = "resolution480p" | "resolution720p" | "resolution1080p" | "resolution1440p" | "resolution2160p";

/** The resolutions, smallest first (`ExportResolution::ALL`). */
export const RESOLUTIONS: ReadonlyArray<{ size: ResolutionSize; shorterSide: number }> = [
  { size: "resolution480p", shorterSide: 480 },
  { size: "resolution720p", shorterSide: 720 },
  { size: "resolution1080p", shorterSide: 1080 },
  { size: "resolution1440p", shorterSide: 1440 },
  { size: "resolution2160p", shorterSide: 2160 },
];

/** The fixed presets, in the dialog's order. */
export const PRESET_SIZES: ReadonlyArray<{
  size: Exclude<ExportSize, "project" | ResolutionSize>;
  picture: PictureSize;
}> = [
  { size: "youtube1080p", picture: { width: 1920, height: 1080 } },
  { size: "youtube4k", picture: { width: 3840, height: 2160 } },
  { size: "verticalReelsShorts", picture: { width: 1080, height: 1920 } },
  { size: "square1080", picture: { width: 1080, height: 1080 } },
];

/** The longest side the encoders take, in pixels. */
const MAXIMUM_SIDE_IN_PIXELS = 8192;

/** `side × numerator / denominator`, rounded to the nearest even number, as the engine does. */
export function nearestEvenProportion(side: number, numerator: number, denominator: number): number {
  return Math.floor((side * numerator + denominator) / (2 * denominator)) * 2;
}

/**
 * The size with `shorterSide` as its shorter side and the shape of `canvas`,
 * or `null` when its longer side would pass 8192 pixels.
 */
export function resolutionPictureSize(shorterSide: number, canvas: PictureSize): PictureSize | null {
  const picture =
    canvas.width >= canvas.height
      ? { width: nearestEvenProportion(shorterSide, canvas.width, canvas.height), height: shorterSide }
      : { width: shorterSide, height: nearestEvenProportion(shorterSide, canvas.height, canvas.width) };
  return Math.max(picture.width, picture.height) > MAXIMUM_SIDE_IN_PIXELS ? null : picture;
}

/** The picture size of an export size for a project of `canvas`. */
export function pictureSizeOf(size: ExportSize, canvas: PictureSize): PictureSize {
  const resolution = RESOLUTIONS.find((candidate) => candidate.size === size);
  if (resolution) {
    return resolutionPictureSize(resolution.shorterSide, canvas) ?? canvas;
  }
  return PRESET_SIZES.find((preset) => preset.size === size)?.picture ?? canvas;
}

export function shapeOf(picture: PictureSize): Shape {
  if (picture.width === picture.height) {
    return "square";
  }
  return picture.width > picture.height ? "horizontal" : "vertical";
}

/** Exactly the same proportions (1280 × 720 and 3840 × 2160 do; 1080 × 1920 does not). */
export function haveSameShape(first: PictureSize, second: PictureSize): boolean {
  return first.width * second.height === first.height * second.width;
}

/**
 * Whether `size` has the shape of `reference` to the pixel: drawn at `size`,
 * the reference's picture would miss or overflow by at most one pixel on one
 * side (854 × 480 has the shape of 1920 × 1080). `kadr_engine::export_presets::has_shape_of`.
 */
export function hasShapeOf(size: PictureSize, reference: PictureSize): boolean {
  const crossDifference = Math.abs(size.width * reference.height - size.height * reference.width);
  return crossDifference <= reference.height || crossDifference <= reference.width;
}

/** H.264 bits per pixel and frame at "High" quality: about 6 Mbit/s for 1080p30. */
const BITS_PER_PIXEL_PER_FRAME = 0.1;
/** "Fast" files are larger for the same picture. */
const FAST_SIZE_FACTOR = 1.6;
const AUDIO_BITS_PER_SECOND = 192_000;

/** An estimate of the exported file's size, in bytes. */
export function estimatedFileSizeInBytes(
  picture: PictureSize,
  framesPerSecond: number,
  durationSeconds: number,
  quality: "high" | "fast",
): number {
  const videoBitsPerSecond =
    picture.width * picture.height * framesPerSecond * BITS_PER_PIXEL_PER_FRAME * (quality === "fast" ? FAST_SIZE_FACTOR : 1);
  return ((videoBitsPerSecond + AUDIO_BITS_PER_SECOND) * durationSeconds) / 8;
}

/** One row of the export dialog. */
export interface ExportChoice {
  size: ExportSize;
  picture: PictureSize;
}

/**
 * The dialog's rows for a project of `canvas`: the project format and the
 * resolutions in its shape (not its own size twice, none past 8192 pixels),
 * then the fixed presets of another shape (those of its shape repeat a resolution).
 */
export function exportChoicesFor(canvas: PictureSize): { projectShape: ExportChoice[]; otherShapes: ExportChoice[] } {
  const resolutions = RESOLUTIONS.flatMap(({ size, shorterSide }) => {
    const picture = resolutionPictureSize(shorterSide, canvas);
    return picture && !(picture.width === canvas.width && picture.height === canvas.height) ? [{ size, picture }] : [];
  });
  return {
    projectShape: [{ size: "project", picture: canvas }, ...resolutions],
    otherShapes: PRESET_SIZES.filter((preset) => !hasShapeOf(preset.picture, canvas)).map(({ size, picture }) => ({
      size,
      picture,
    })),
  };
}
