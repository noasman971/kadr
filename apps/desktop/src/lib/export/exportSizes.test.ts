import { describe, expect, it } from "vitest";

import {
  estimatedFileSizeInBytes,
  estimatedSoundFileSizeInBytes,
  exportChoicesFor,
  gifPictureSize,
  hasShapeOf,
  haveSameShape,
  pictureSizeOf,
  resolutionPictureSize,
  shapeOf,
  videoBitsPerSecond,
} from "./exportSizes";

describe("export sizes", () => {
  const canvas = { width: 1280, height: 720 };

  it("uses the project's canvas for the project format", () => {
    expect(pictureSizeOf("project", canvas)).toEqual(canvas);
    expect(pictureSizeOf("youtube4k", canvas)).toEqual({ width: 3840, height: 2160 });
  });

  it("tells shapes apart exactly", () => {
    expect(haveSameShape(canvas, { width: 3840, height: 2160 })).toBe(true);
    expect(haveSameShape(canvas, { width: 1080, height: 1920 })).toBe(false);
    expect(shapeOf({ width: 1080, height: 1920 })).toBe("vertical");
    expect(shapeOf({ width: 1080, height: 1080 })).toBe("square");
    expect(shapeOf(canvas)).toBe("horizontal");
  });

  it("estimates about 18 MB for 24 s of 1080p at 30 fps", () => {
    const fullHd = { width: 1920, height: 1080 };
    const recommended = { codec: "h264", quality: "recommended", customMegabitsPerSecond: 8 } as const;
    const bytes = estimatedFileSizeInBytes(fullHd, 30, 24, recommended);
    expect(bytes / 1_000_000).toBeGreaterThan(17);
    expect(bytes / 1_000_000).toBeLessThan(20);
    expect(estimatedFileSizeInBytes(fullHd, 30, 24, { ...recommended, quality: "draft" })).toBeGreaterThan(bytes);
    expect(estimatedFileSizeInBytes(fullHd, 30, 24, { ...recommended, quality: "smaller" })).toBeLessThan(bytes);
    expect(estimatedFileSizeInBytes(fullHd, 30, 24, { ...recommended, quality: "higher" })).toBeGreaterThan(bytes);
    expect(estimatedFileSizeInBytes(fullHd, 30, 24, { ...recommended, codec: "hevc" })).toBeLessThan(bytes);
    // 8 Mbit/s of video and 192 kbit/s of sound for 10 s.
    expect(estimatedFileSizeInBytes(fullHd, 30, 10, { ...recommended, quality: "custom" })).toBeCloseTo(10_240_000, -3);
  });

  it("never estimates a named level below half a megabit", () => {
    const tiny = videoBitsPerSecond({ width: 64, height: 64 }, 10, { codec: "hevc", quality: "smaller", customMegabitsPerSecond: 1 });
    expect(tiny).toBe(500_000);
  });

  it("estimates the sound alone", () => {
    expect(estimatedSoundFileSizeInBytes("wav", 10, 48_000)).toBe(44 + 1_920_000);
    expect(estimatedSoundFileSizeInBytes("m4a", 10, 48_000)).toBe(240_000);
    expect(estimatedSoundFileSizeInBytes("mp3", 10, 48_000)).toBe(320_000);
  });

  it("sizes GIFs in the project's shape, never larger than it", () => {
    expect(gifPictureSize({ width: 1920, height: 1080 }, 320)).toEqual({ width: 568, height: 320 });
    expect(gifPictureSize({ width: 1080, height: 1920 }, 480)).toEqual({ width: 480, height: 854 });
    expect(gifPictureSize({ width: 400, height: 300 }, 480)).toEqual({ width: 400, height: 300 });
  });
});

describe("resolutions", () => {
  const landscape = { width: 1920, height: 1080 };

  // The same sizes as the engine's `resolutions_follow_the_project_shape_with_even_sides`.
  it("keep the project's shape with even sides, as the engine computes them", () => {
    expect(pictureSizeOf("resolution480p", landscape)).toEqual({ width: 854, height: 480 });
    expect(pictureSizeOf("resolution720p", landscape)).toEqual({ width: 1280, height: 720 });
    expect(pictureSizeOf("resolution1440p", landscape)).toEqual({ width: 2560, height: 1440 });
    expect(pictureSizeOf("resolution2160p", landscape)).toEqual({ width: 3840, height: 2160 });
    expect(pictureSizeOf("resolution720p", { width: 1080, height: 1920 })).toEqual({ width: 720, height: 1280 });
    expect(pictureSizeOf("resolution480p", { width: 1080, height: 1920 })).toEqual({ width: 480, height: 854 });
    expect(pictureSizeOf("resolution1440p", { width: 1080, height: 1350 })).toEqual({ width: 1440, height: 1800 });
    expect(pictureSizeOf("resolution480p", { width: 1440, height: 1080 })).toEqual({ width: 640, height: 480 });
    expect(pictureSizeOf("resolution2160p", { width: 2560, height: 1080 })).toEqual({ width: 5120, height: 2160 });
    expect(pictureSizeOf("resolution1080p", { width: 1080, height: 1080 })).toEqual({ width: 1080, height: 1080 });
    expect(pictureSizeOf("resolution480p", { width: 1000, height: 700 })).toEqual({ width: 686, height: 480 });
  });

  it("are refused past 8192 pixels", () => {
    expect(resolutionPictureSize(2160, { width: 8192, height: 1080 })).toBeNull();
  });

  it("have the shape of their project to the pixel", () => {
    expect(hasShapeOf({ width: 854, height: 480 }, landscape)).toBe(true);
    expect(hasShapeOf({ width: 852, height: 480 }, landscape)).toBe(true);
    expect(hasShapeOf({ width: 856, height: 480 }, landscape)).toBe(false);
    expect(hasShapeOf({ width: 854, height: 482 }, landscape)).toBe(false);
    expect(hasShapeOf({ width: 1080, height: 1920 }, landscape)).toBe(false);
  });
});

describe("the export dialog's rows", () => {
  it("offer the resolutions in the project's shape, then only presets of another shape", () => {
    const choices = exportChoicesFor({ width: 1920, height: 1080 });
    expect(choices.projectShape.map((choice) => choice.size)).toEqual([
      "project",
      "resolution480p",
      "resolution720p",
      "resolution1440p",
      "resolution2160p",
    ]);
    expect(choices.otherShapes.map((choice) => choice.size)).toEqual(["verticalReelsShorts", "square1080"]);
  });

  it("show a vertical project its own sizes and the horizontal presets", () => {
    const choices = exportChoicesFor({ width: 1080, height: 1920 });
    expect(choices.projectShape.find((choice) => choice.size === "resolution720p")?.picture).toEqual({
      width: 720,
      height: 1280,
    });
    expect(choices.otherShapes.map((choice) => choice.size)).toEqual(["youtube1080p", "youtube4k", "square1080"]);
  });
});
