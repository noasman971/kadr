// The picture tool's settings (phase 9n): sliders shown as the desktop shows
// them, and crops made by dragging an edge.

import { describe, expect, it } from "vitest";

import type { ClipView, CropView } from "$desktop/api/types";

import {
  ADVANCED_COLOR_SLIDERS,
  BASIC_COLOR_SLIDERS,
  NEUTRAL_COLOR,
  colorSettingsOf,
  cropAfterEdgeDrag,
  cropChanges,
  hasColorChanges,
  settingOfShown,
  shownValueOf,
} from "./pictureSettings";

const NO_CROP: CropView = { left: 0, top: 0, right: 0, bottom: 0 };

function clipWith(changes: Partial<ClipView>): ClipView {
  return { colorAdjustment: null, sharpen: null, vignette: null, colorLut: null, ...changes } as unknown as ClipView;
}

describe("the colour sliders", () => {
  it("start with exposure, contrast, saturation and temperature", () => {
    expect(BASIC_COLOR_SLIDERS.map((slider) => slider.name)).toEqual(["exposure", "contrast", "saturation", "temperature"]);
    expect(ADVANCED_COLOR_SLIDERS.map((slider) => slider.name)).not.toContain("exposure");
  });

  it("show a clip without colour changes as neutral", () => {
    const clip = clipWith({});
    expect(colorSettingsOf(clip)).toEqual(NEUTRAL_COLOR);
    expect(hasColorChanges(clip)).toBe(false);
  });

  it("show percentages for factors and send them back as factors", () => {
    const clip = clipWith({
      colorAdjustment: {
        effectId: 4,
        isEnabled: true,
        exposure: 0.5,
        contrast: 1.2,
        saturation: 0.8,
        temperature: -0.25,
        tint: 0,
        hue: 30,
        highlights: 0,
        shadows: 0,
      },
      vignette: { amount: 0.4, softness: 0.7 },
    });
    const settings = colorSettingsOf(clip);
    const [exposure, contrast, saturation, temperature] = BASIC_COLOR_SLIDERS;
    expect(exposure && shownValueOf(exposure, settings)).toBe(0.5);
    expect(contrast && shownValueOf(contrast, settings)).toBe(120);
    expect(saturation && shownValueOf(saturation, settings)).toBe(80);
    expect(temperature && shownValueOf(temperature, settings)).toBe(-25);
    expect(contrast && settingOfShown(contrast, 150)).toBe(1.5);
    expect(settings.vignetteSoftness).toBe(0.7);
    expect(hasColorChanges(clip)).toBe(true);
  });
});

describe("cropping by an edge", () => {
  it("moves the dragged side only, towards the centre", () => {
    expect(cropAfterEdgeDrag(NO_CROP, "left", 0.2)).toEqual({ ...NO_CROP, left: 0.2 });
    expect(cropAfterEdgeDrag({ ...NO_CROP, bottom: 0.3 }, "bottom", -0.1)).toEqual({ ...NO_CROP, bottom: 0.2 });
  });

  it("never goes past the picture's edge nor leaves less than a twentieth", () => {
    expect(cropAfterEdgeDrag(NO_CROP, "top", -0.5).top).toBe(0);
    expect(cropAfterEdgeDrag(NO_CROP, "right", 2).right).toBe(0.9);
    expect(cropAfterEdgeDrag({ ...NO_CROP, left: 0.6 }, "right", 0.6).right).toBeCloseTo(0.35, 6);
  });

  it("sends only the sides that changed", () => {
    expect(cropChanges(NO_CROP, { ...NO_CROP, top: 0.1 })).toEqual({ top: 0.1 });
    expect(cropChanges(NO_CROP, NO_CROP)).toEqual({});
  });
});
