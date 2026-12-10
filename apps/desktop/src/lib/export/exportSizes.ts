// The export presets as the dialog shows them, their shapes, and an estimate of
// the file size. The back end owns the real sizes (`kadr_engine::export_presets`);
// these mirror them for display, the rounding and the shape rule included
// (decision 0080).

import type { ExportQuality, ExportSize, ExportVideoCodec } from "../api/types";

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

/** H.264 bits per pixel and frame of each named level (`kadr_media::VideoQuality`): about 3, 6 and 12 Mbit/s for 1080p30. */
const BITS_PER_PIXEL_PER_FRAME = { smaller: 0.05, recommended: 0.1, higher: 0.2 } as const;
/** HEVC needs this share of H.264's bits for the same picture (`VideoCodec::bits_per_h264_bit`). */
const HEVC_BITS_PER_H264_BIT = 0.6;
/** The lowest bit rate a named level gives. */
const MINIMUM_NAMED_LEVEL_BITS_PER_SECOND = 500_000;
/** "Draft" files are larger for the same picture. */
const DRAFT_SIZE_FACTOR = 1.6;
const BITS_PER_MEGABIT = 1_000_000;

/** The lowest and highest custom bit rates, in megabits per second (`VideoQuality::MINIMUM_CUSTOM_BITS_PER_SECOND`…). */
export const CUSTOM_MEGABITS_PER_SECOND = { minimum: 0.1, maximum: 200 } as const;

/** The sound's bit rate in exported files: AAC in MP4 and M4A, MP3 (`kadr_media::export_formats`). */
export const SOUND_BITS_PER_SECOND = { m4a: 192_000, mp3: 256_000 } as const;

export interface VideoQualitySettings {
  codec: ExportVideoCodec;
  quality: ExportQuality;
  customMegabitsPerSecond: number;
}

/** The video's average bit rate, as the engine aims for it (`VideoQuality::video_bits_per_second`). */
export function videoBitsPerSecond(picture: PictureSize, framesPerSecond: number, settings: VideoQualitySettings): number {
  if (settings.quality === "custom") {
    return settings.customMegabitsPerSecond * BITS_PER_MEGABIT;
  }
  const level = settings.quality === "draft" ? "recommended" : settings.quality;
  const codecFactor = settings.codec === "hevc" ? HEVC_BITS_PER_H264_BIT : 1;
  const bitsPerSecond = Math.max(
    picture.width * picture.height * framesPerSecond * BITS_PER_PIXEL_PER_FRAME[level] * codecFactor,
    MINIMUM_NAMED_LEVEL_BITS_PER_SECOND,
  );
  return settings.quality === "draft" ? bitsPerSecond * DRAFT_SIZE_FACTOR : bitsPerSecond;
}

/** An estimate of an exported video's size, in bytes. */
export function estimatedFileSizeInBytes(
  picture: PictureSize,
  framesPerSecond: number,
  durationSeconds: number,
  settings: VideoQualitySettings,
): number {
  return ((videoBitsPerSecond(picture, framesPerSecond, settings) + SOUND_BITS_PER_SECOND.m4a) * durationSeconds) / 8;
}

/** An estimate of the sound alone's file size, in bytes: WAV is 16-bit stereo. */
export function estimatedSoundFileSizeInBytes(format: "m4a" | "wav" | "mp3", durationSeconds: number, sampleRate: number): number {
  if (format === "wav") {
    const WAV_HEADER_BYTES = 44;
    return WAV_HEADER_BYTES + durationSeconds * sampleRate * 2 * 2;
  }
  return (SOUND_BITS_PER_SECOND[format] * durationSeconds) / 8;
}

/** The GIF sizes the dialog offers, by their shorter side (`kadr_engine::GIF_SHORTER_SIDE_CHOICES`). */
export const GIF_SHORTER_SIDES = [240, 320, 480] as const;
/** The GIF frame rates the dialog offers (`GIF_FRAME_RATE_CHOICES`). */
export const GIF_FRAME_RATES = [10, 15, 20, 25] as const;
export const DEFAULT_GIF_SHORTER_SIDE = 320;
export const DEFAULT_GIF_FRAME_RATE = 15;
/** The longest GIF (`MAXIMUM_GIF_DURATION`). */
export const MAXIMUM_GIF_SECONDS = 60;
/**
 * What a GIF weighs per pixel and frame when every pixel changes every frame:
 * measured on FFmpeg's zooming `mandelbrot` source, 0.58 at 568 × 320 and
 * 15 fps, 0.68 at 426 × 240 and 10 fps. A still camera makes smaller GIFs
 * (only the changed part of each frame is written), so this is near the top.
 */
const GIF_BYTES_PER_PIXEL_PER_FRAME = 0.6;

/** A GIF's size: the project's shape with `shorterSide`, never larger than the project (`gif_picture_size`). */
export function gifPictureSize(canvas: PictureSize, shorterSide: number): PictureSize {
  if (shorterSide >= Math.min(canvas.width, canvas.height)) {
    return canvas;
  }
  return resolutionPictureSize(shorterSide, canvas) ?? canvas;
}

/** An estimate of a GIF's size, in bytes: rough, as it depends on how much the pictures move. */
export function estimatedGifSizeInBytes(picture: PictureSize, framesPerSecond: number, durationSeconds: number): number {
  return picture.width * picture.height * framesPerSecond * durationSeconds * GIF_BYTES_PER_PIXEL_PER_FRAME;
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
