// The picture tool's settings (phase 9n, decision record 0153): a clip's
// colour as the sliders show it (the desktop's ranges, `ClipInspector`), its
// crop changed by dragging an edge of its picture on the preview, and the
// blend modes and background fills offered.

import type { BlendModeName, ClipView, ColorSettings, CropView } from "$desktop/api/types";

/** A colour setting the sliders change. */
export type ColorSettingName = keyof ColorSettings;

/** One slider: the setting, its range as shown, and how the shown number maps to the setting. */
export interface ColorSlider {
  name: ColorSettingName;
  /** The shown range: percent for most, stops for exposure, degrees for hue. */
  minimum: number;
  maximum: number;
  step: number;
  /** The setting is the shown number divided by this (100 for percent). */
  shownPerUnit: number;
}

/** The colour of a clip with no adjustment, no sharpening and no vignette. */
export const NEUTRAL_COLOR: ColorSettings = {
  exposure: 0,
  contrast: 1,
  saturation: 1,
  temperature: 0,
  tint: 0,
  hue: 0,
  highlights: 0,
  shadows: 0,
  sharpen: 0,
  vignette: 0,
  vignetteSoftness: 0.5,
};

/** The four sliders shown first. */
export const BASIC_COLOR_SLIDERS: readonly ColorSlider[] = [
  { name: "exposure", minimum: -4, maximum: 4, step: 0.1, shownPerUnit: 1 },
  { name: "contrast", minimum: 0, maximum: 200, step: 1, shownPerUnit: 100 },
  { name: "saturation", minimum: 0, maximum: 200, step: 1, shownPerUnit: 100 },
  { name: "temperature", minimum: -100, maximum: 100, step: 1, shownPerUnit: 100 },
];

/** The sliders under *Advanced*. */
export const ADVANCED_COLOR_SLIDERS: readonly ColorSlider[] = [
  { name: "highlights", minimum: -100, maximum: 100, step: 1, shownPerUnit: 100 },
  { name: "shadows", minimum: -100, maximum: 100, step: 1, shownPerUnit: 100 },
  { name: "tint", minimum: -100, maximum: 100, step: 1, shownPerUnit: 100 },
  { name: "hue", minimum: -180, maximum: 180, step: 1, shownPerUnit: 1 },
  { name: "sharpen", minimum: 0, maximum: 100, step: 1, shownPerUnit: 100 },
  { name: "vignette", minimum: 0, maximum: 100, step: 1, shownPerUnit: 100 },
];

/** The blend modes, in the desktop's order. */
export const BLEND_MODES: readonly BlendModeName[] = [
  "normal",
  "multiply",
  "screen",
  "overlay",
  "add",
  "darken",
  "lighten",
  "softLight",
  "difference",
];

/** The key colours offered before the eyedropper: green and blue screens. */
export const KEY_COLORS: readonly string[] = ["#00B140", "#0047BB"];

/** How much of the picture a crop may take from one side, and from two opposite sides together. */
const LARGEST_CROP_FRACTION = 0.9;
const SMALLEST_SHOWN_FRACTION = 0.05;

/** `clip`'s colour as the sliders show it. */
export function colorSettingsOf(clip: ClipView): ColorSettings {
  const adjustment = clip.colorAdjustment;
  return {
    ...NEUTRAL_COLOR,
    ...(adjustment
      ? {
          exposure: adjustment.exposure,
          contrast: adjustment.contrast,
          saturation: adjustment.saturation,
          temperature: adjustment.temperature,
          tint: adjustment.tint,
          hue: adjustment.hue,
          highlights: adjustment.highlights,
          shadows: adjustment.shadows,
        }
      : {}),
    sharpen: clip.sharpen ?? 0,
    vignette: clip.vignette?.amount ?? 0,
    vignetteSoftness: clip.vignette?.softness ?? NEUTRAL_COLOR.vignetteSoftness,
  };
}

/** The number a slider shows for `settings`. */
export function shownValueOf(slider: ColorSlider, settings: ColorSettings): number {
  return Math.round(settings[slider.name] * slider.shownPerUnit * 10) / 10;
}

/** The setting for the number `shown` on `slider`. */
export function settingOfShown(slider: ColorSlider, shown: number): number {
  return shown / slider.shownPerUnit;
}

/** Whether any colour setting differs from the neutral one. */
export function hasColorChanges(clip: ClipView): boolean {
  return clip.colorAdjustment !== null || clip.sharpen !== null || clip.vignette !== null;
}

/** An edge of a clip's picture, dragged to crop it. */
export type CropEdge = "left" | "top" | "right" | "bottom";

/**
 * The crop after dragging `edge` by `moved` of the picture's size towards its
 * centre (negative: outwards), as fractions of the source: a side takes at most
 * 90 % and the two opposite sides leave at least 5 % shown.
 */
export function cropAfterEdgeDrag(crop: CropView, edge: CropEdge, moved: number): CropView {
  const opposite: Record<CropEdge, CropEdge> = { left: "right", right: "left", top: "bottom", bottom: "top" };
  const largest = Math.min(LARGEST_CROP_FRACTION, 1 - SMALLEST_SHOWN_FRACTION - crop[opposite[edge]]);
  const amount = Math.min(Math.max(crop[edge] + moved, 0), Math.max(largest, 0));
  return { ...crop, [edge]: Math.round(amount * 10_000) / 10_000 };
}

/** The sides of `after` that differ from `before`. */
export function cropChanges(before: CropView, after: CropView): Partial<CropView> {
  const changes: Partial<CropView> = {};
  for (const edge of ["left", "top", "right", "bottom"] as const) {
    if (after[edge] !== before[edge]) {
      changes[edge] = after[edge];
    }
  }
  return changes;
}
