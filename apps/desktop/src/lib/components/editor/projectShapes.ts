// The project inspector's format choices (docs/ux.md, "The project inspector"):
// the shapes a project can take, the sizes a new shape gets, and the frame
// rates offered. The back end checks and rounds every size again.

import type { FrameRateChoice, SettingsView } from "../../api/types";
import { nearestEvenProportion, type PictureSize } from "../../export/exportSizes";

export type ProjectShape = "landscape" | "vertical" | "square" | "portrait" | "classic" | "cinema";

interface ShapeProportion {
  shape: ProjectShape;
  width: number;
  height: number;
}

const LANDSCAPE: ShapeProportion = { shape: "landscape", width: 16, height: 9 };

/** The shapes, each as its proportion (width : height), in the order the inspector offers them. */
export const PROJECT_SHAPES: ReadonlyArray<ShapeProportion> = [
  LANDSCAPE,
  { shape: "vertical", width: 9, height: 16 },
  { shape: "square", width: 1, height: 1 },
  { shape: "portrait", width: 4, height: 5 },
  { shape: "classic", width: 4, height: 3 },
  // 2560 × 1080, the "21:9" of screens and cameras.
  { shape: "cinema", width: 64, height: 27 },
];

/** The sides the canvas takes, in pixels (`validation.rs`). */
export const SMALLEST_CANVAS_SIDE = 16;
export const LARGEST_CANVAS_SIDE = 8192;

/**
 * The canvas a project of `canvas` gets in `shape`: its shorter side is kept,
 * the other follows the shape, rounded to an even number; a side that would
 * pass 8192 pixels is 8192 and the shorter side follows it.
 */
export function canvasInShape(shape: ProjectShape, canvas: PictureSize): PictureSize {
  const proportion = PROJECT_SHAPES.find((candidate) => candidate.shape === shape) ?? LANDSCAPE;
  const longer = Math.max(proportion.width, proportion.height);
  const shorter = Math.min(proportion.width, proportion.height);
  let shorterSide = Math.min(canvas.width, canvas.height);
  let longerSide = nearestEvenProportion(shorterSide, longer, shorter);
  if (longerSide > LARGEST_CANVAS_SIDE) {
    longerSide = LARGEST_CANVAS_SIDE;
    shorterSide = nearestEvenProportion(LARGEST_CANVAS_SIDE, shorter, longer);
  }
  return proportion.width >= proportion.height
    ? { width: longerSide, height: shorterSide }
    : { width: shorterSide, height: longerSide };
}

/** The shape of `canvas`: the one that choosing again would change nothing, or `null` (a custom size). */
export function shapeOfCanvas(canvas: PictureSize): ProjectShape | null {
  const found = PROJECT_SHAPES.find(({ shape }) => {
    const inShape = canvasInShape(shape, canvas);
    return inShape.width === canvas.width && inShape.height === canvas.height;
  });
  return found?.shape ?? null;
}

/** The frame rates offered, each as the exact fraction the project stores. */
export const FRAME_RATE_CHOICES: ReadonlyArray<{ choice: FrameRateChoice; numerator: number; denominator: number }> = [
  { choice: "23.976", numerator: 24_000, denominator: 1001 },
  { choice: "24", numerator: 24, denominator: 1 },
  { choice: "25", numerator: 25, denominator: 1 },
  { choice: "29.97", numerator: 30_000, denominator: 1001 },
  { choice: "30", numerator: 30, denominator: 1 },
  { choice: "50", numerator: 50, denominator: 1 },
  { choice: "59.94", numerator: 60_000, denominator: 1001 },
  { choice: "60", numerator: 60, denominator: 1 },
];

/** The choice that is the project's frame rate exactly, or `null` (a rate taken from a video). */
export function frameRateChoiceOf(settings: SettingsView): FrameRateChoice | null {
  const found = FRAME_RATE_CHOICES.find(
    ({ numerator, denominator }) =>
      numerator * settings.frameRateDenominator === settings.frameRateNumerator * denominator,
  );
  return found?.choice ?? null;
}
