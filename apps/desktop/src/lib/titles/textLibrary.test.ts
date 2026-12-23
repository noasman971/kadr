import { describe, expect, it } from "vitest";

import { decodeRgbaPictures } from "../api/binaryMessages";
import type { TextLibraryView } from "../api/types";
import { isMessageKey } from "../i18n/i18n.svelte";
import { TEXT_ANIMATION_KINDS, TEXT_LOOP_KINDS } from "../state/textAnimationEdits";
import {
  animationLabel,
  fontsByCategory,
  loopLabel,
  templateCategoryLabel,
  templateLabel,
  templatesByCategory,
} from "./textLibrary";

const LIBRARY: TextLibraryView = {
  templateCategories: ["trending", "titles"],
  templates: [
    { id: "bold_caption", category: "trending", cycle: null },
    { id: "big_headline", category: "titles", cycle: null },
    { id: "impact", category: "titles", cycle: null },
  ],
  titleStyles: { styles: [], unreadableCount: 0, problem: null },
  animations: [],
  loops: [],
  fontCategories: ["bold", "elegant"],
  fonts: [
    { family: "Inter", categories: ["bold"] },
    { family: "Abril Fatface", categories: ["elegant", "bold"] },
  ],
};

describe("text library", () => {
  it("names every animation and loop, each listed once", () => {
    expect(new Set(TEXT_ANIMATION_KINDS).size).toBe(28);
    expect(TEXT_ANIMATION_KINDS).toHaveLength(28);
    expect(new Set(TEXT_LOOP_KINDS).size).toBe(12);
    for (const label of [...TEXT_ANIMATION_KINDS.map(animationLabel), ...TEXT_LOOP_KINDS.map(loopLabel)]) {
      expect(isMessageKey(label), label).toBe(true);
    }
  });

  it("puts templates and fonts under their headings", () => {
    const templates = templatesByCategory(LIBRARY);
    expect(templates.map((group) => group.items.map((template) => template.id))).toEqual([
      ["bold_caption"],
      ["big_headline", "impact"],
    ]);
    expect(isMessageKey(templateCategoryLabel("trending"))).toBe(true);
    expect(isMessageKey(templateLabel("big_headline"))).toBe(true);
    const fonts = fontsByCategory(LIBRARY);
    expect(fonts.map((group) => group.items.map((font) => font.family))).toEqual([["Inter"], ["Abril Fatface"]]);
    expect(fonts.every((group) => isMessageKey(group.label))).toBe(true);
  });

  it("reads the tiles of one message", () => {
    const message = new Uint8Array([1, 0, 0, 0, 1, 0, 0, 0, 9, 8, 7, 6, 2, 0, 0, 0, 1, 0, 0, 0, 1, 2, 3, 4, 5, 6, 7, 8]);
    const pictures = decodeRgbaPictures(message.buffer, 2);
    expect(pictures.map((picture) => [picture.width, picture.height])).toEqual([
      [1, 1],
      [2, 1],
    ]);
    expect([...(pictures[1]?.pixels ?? [])]).toEqual([1, 2, 3, 4, 5, 6, 7, 8]);
  });
});
