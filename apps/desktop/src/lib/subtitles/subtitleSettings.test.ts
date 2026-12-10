import { describe, expect, it } from "vitest";

import type { SubtitleStyleView } from "../api/types";
import { isSubtitleFilePath, pickedColorChange, subtitleFileNameFor, withHexAlpha } from "./subtitleSettings";

function style(changes: Partial<SubtitleStyleView>): SubtitleStyleView {
  return {
    fontFamily: "Inter",
    fontSize: 48,
    isBold: false,
    isItalic: false,
    letterCase: "asTyped",
    letterSpacing: 0,
    textColor: "#FFFFFFFF",
    backdrop: "box",
    backdropColor: "#000000B3",
    outlineWidth: null,
    placement: "bottom",
    margin: 60,
    maximumLineWidth: 0.8,
    shadow: null,
    glow: null,
    ...changes,
  };
}

describe("subtitle settings", () => {
  it("keeps the opacity of the current colour when a new one is picked", () => {
    expect(withHexAlpha("#ff8800", "#000000B3")).toBe("#FF8800B3");
    expect(withHexAlpha("#ffffff", "#000000")).toBe("#FFFFFFFF");
  });

  it("keeps the opacity the track has when its colour is picked", () => {
    expect(pickedColorChange(style({}), "backdropColor", "#ff0000")).toEqual({ backdropColor: "#FF0000B3" });
    expect(pickedColorChange(style({ textColor: "#FFFFFF80" }), "textColor", "#00ff00")).toEqual({
      textColor: "#00FF0080",
    });
  });

  it("changes nothing when the track has no backdrop or no style any more", () => {
    // The inspector closes as the picker reports: the track may have lost its backdrop, or be gone.
    expect(pickedColorChange(style({ backdrop: "none", backdropColor: null }), "backdropColor", "#ff0000")).toBeNull();
    expect(pickedColorChange(undefined, "textColor", "#ff0000")).toBeNull();
    expect(pickedColorChange(null, "backdropColor", "#ff0000")).toBeNull();
  });

  it("offers the track's name as the exported file's name", () => {
    expect(subtitleFileNameFor("interview")).toBe("interview.srt");
    expect(subtitleFileNameFor('a/b: "c"')).toBe("a b   c.srt");
    expect(subtitleFileNameFor("  ")).toBe("subtitles.srt");
  });

  it("recognises subtitle files by their extension", () => {
    expect(isSubtitleFilePath("C:\\Videos\\Interview.SRT")).toBe(true);
    expect(isSubtitleFilePath("/videos/clip.mp4")).toBe(false);
    expect(isSubtitleFilePath("/videos/srt")).toBe(false);
  });
});
