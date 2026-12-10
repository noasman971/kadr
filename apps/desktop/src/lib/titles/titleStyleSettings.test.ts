import { describe, expect, it } from "vitest";

import type { FontFacesView, TitleStylesView } from "../api/types";
import { isMessageKey } from "../i18n/i18n.svelte";
import {
  BUILT_IN_STYLE_NAMES,
  builtInStyleLabel,
  faceButtonLabel,
  fontFaceNotes,
  opacityPercentOf,
  savedStyleNamed,
  styleNameProblem,
  withOpacityPercent,
} from "./titleStyleSettings";

const ALL_FACES: FontFacesView = { isInstalled: true, hasBoldFace: true, hasItalicFace: true };
const NO_FACES: FontFacesView = { isInstalled: true, hasBoldFace: false, hasItalicFace: false };

describe("title style settings", () => {
  it("reads and sets the opacity of a #RRGGBBAA colour", () => {
    expect(opacityPercentOf("#00000099")).toBe(60);
    expect(opacityPercentOf("#FFFFFF")).toBe(100);
    expect(withOpacityPercent("#ff8800CC", 50)).toBe("#FF880080");
    expect(withOpacityPercent("#000000", 0)).toBe("#00000000");
    expect(withOpacityPercent("#000000", 140)).toBe("#000000FF");
  });

  it("names every built-in style in the interface's words", () => {
    for (const name of BUILT_IN_STYLE_NAMES) {
      const label = builtInStyleLabel({ name, isBuiltIn: true });
      expect(label).not.toBeNull();
      expect(isMessageKey(label ?? "")).toBe(true);
    }
    expect(builtInStyleLabel({ name: "neon", isBuiltIn: false })).toBeNull();
    expect(builtInStyleLabel({ name: "future_style", isBuiltIn: true })).toBeNull();
  });

  it("refuses the names the back end refuses", () => {
    expect(styleNameProblem("  ")).toBe("titleStyle.nameEmpty");
    expect(styleNameProblem("x".repeat(61))).toBe("titleStyle.nameTooLong");
    expect(styleNameProblem("é".repeat(60))).toBeNull();
    expect(styleNameProblem(" Neon ")).toBe("titleStyle.nameBuiltIn");
    expect(styleNameProblem("My titles")).toBeNull();
  });

  it("finds the saved style a name would replace, in any case", () => {
    const styles: TitleStylesView = {
      styles: [
        { name: "neon", isBuiltIn: true },
        { name: "My Titles", isBuiltIn: false },
      ],
      unreadableCount: 0,
      problem: null,
    };
    expect(savedStyleNamed(styles, " my titles ")?.name).toBe("My Titles");
    expect(savedStyleNamed(styles, "neon")).toBeUndefined();
    expect(savedStyleNamed(null, "anything")).toBeUndefined();
  });

  it("says when bold and italic are made by Kadr, or the font is missing", () => {
    expect(fontFaceNotes(null, true, true)).toEqual([]);
    expect(fontFaceNotes(ALL_FACES, true, true)).toEqual([]);
    expect(fontFaceNotes(NO_FACES, true, false)).toEqual(["titleStyle.boldMade"]);
    expect(fontFaceNotes(NO_FACES, true, true)).toEqual(["titleStyle.boldMade", "titleStyle.italicMade"]);
    expect(fontFaceNotes({ ...NO_FACES, isInstalled: false }, true, true)).toEqual(["titleStyle.fontMissing"]);
    expect(faceButtonLabel(ALL_FACES, "bold")).toBe("titleStyle.boldReal");
    expect(faceButtonLabel(NO_FACES, "italic")).toBe("titleStyle.italicMadeShort");
    expect(faceButtonLabel(null, "bold")).toBe("titleStyle.bold");
  });
});
