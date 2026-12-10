import { describe, expect, it } from "vitest";

import type { SettingsView } from "../../api/types";
import { canvasInShape, frameRateChoiceOf, shapeOfCanvas } from "./projectShapes";

describe("project shapes", () => {
  it("keep the shorter side and round the other to an even number", () => {
    const landscape = { width: 1920, height: 1080 };
    expect(canvasInShape("vertical", landscape)).toEqual({ width: 1080, height: 1920 });
    expect(canvasInShape("square", landscape)).toEqual({ width: 1080, height: 1080 });
    expect(canvasInShape("portrait", landscape)).toEqual({ width: 1080, height: 1350 });
    expect(canvasInShape("classic", landscape)).toEqual({ width: 1440, height: 1080 });
    expect(canvasInShape("cinema", landscape)).toEqual({ width: 2560, height: 1080 });
    expect(canvasInShape("landscape", { width: 720, height: 1280 })).toEqual({ width: 1280, height: 720 });
    expect(canvasInShape("landscape", { width: 1000, height: 700 })).toEqual({ width: 1244, height: 700 });
  });

  it("never pass 8192 pixels", () => {
    expect(canvasInShape("cinema", { width: 7680, height: 4320 })).toEqual({ width: 8192, height: 3456 });
    expect(canvasInShape("vertical", { width: 8192, height: 8192 })).toEqual({ width: 4608, height: 8192 });
  });

  it("name the shape a canvas has, and none for a size of its own", () => {
    expect(shapeOfCanvas({ width: 1920, height: 1080 })).toBe("landscape");
    expect(shapeOfCanvas({ width: 720, height: 1280 })).toBe("vertical");
    expect(shapeOfCanvas({ width: 1080, height: 1350 })).toBe("portrait");
    expect(shapeOfCanvas({ width: 2560, height: 1080 })).toBe("cinema");
    expect(shapeOfCanvas({ width: 854, height: 480 })).toBe("landscape");
    expect(shapeOfCanvas({ width: 1088, height: 1920 })).toBeNull();
    expect(shapeOfCanvas({ width: 1000, height: 700 })).toBeNull();
  });
});

describe("frame rate choices", () => {
  function settings(frameRateNumerator: number, frameRateDenominator: number): SettingsView {
    return { canvasWidth: 1920, canvasHeight: 1080, frameRateNumerator, frameRateDenominator, audioSampleRate: 48_000, backgroundColor: "#000000ff" };
  }

  it("recognise the project's rate as an exact fraction", () => {
    expect(frameRateChoiceOf(settings(30, 1))).toBe("30");
    expect(frameRateChoiceOf(settings(60, 2))).toBe("30");
    expect(frameRateChoiceOf(settings(24_000, 1001))).toBe("23.976");
    expect(frameRateChoiceOf(settings(60_000, 1001))).toBe("59.94");
    expect(frameRateChoiceOf(settings(3600, 119))).toBeNull();
    expect(frameRateChoiceOf(settings(15, 1))).toBeNull();
  });
});
