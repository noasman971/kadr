// The preview's place above an open sheet (decision record 0145).

import { describe, expect, it } from "vitest";

import { GAP_ABOVE_SHEET, SheetSpace, previewCover } from "./sheetSpace.svelte";

const SCREEN = 900;
const PREVIEW = { top: 80, bottom: 620 };

describe("the preview above a sheet", () => {
  it("keeps its whole height with no sheet, or one below it", () => {
    expect(previewCover(0, SCREEN, PREVIEW, 160)).toBe(0);
    expect(previewCover(250, SCREEN, PREVIEW, 160)).toBe(0);
  });

  it("ends a little above the sheet", () => {
    // A 450-pixel sheet starts at 450: the preview gives up 620 - 450 and the gap.
    expect(previewCover(450, SCREEN, PREVIEW, 160)).toBe(170 + GAP_ABOVE_SHEET);
  });

  it("never gets smaller than its minimum", () => {
    expect(previewCover(850, SCREEN, PREVIEW, 160)).toBe(540 - 160);
  });
});

describe("the open sheets", () => {
  it("covers nothing with no sheet open, or one that does not act on the preview", () => {
    const space = new SheetSpace();
    expect(space.height).toBe(0);
    space.cover(Symbol("export"), 0);
    expect(space.height).toBe(0);
  });

  it("still covers the first sheet's height once a second one over it closes", () => {
    const space = new SheetSpace();
    const sound = Symbol("sound");
    const curve = Symbol("curve");
    space.cover(sound, 420);
    space.cover(curve, 260);
    expect(space.height).toBe(420);
    space.close(curve);
    expect(space.height).toBe(420);
    space.close(sound);
    expect(space.height).toBe(0);
  });

  it("follows a sheet that changes its height", () => {
    const space = new SheetSpace();
    const text = Symbol("text");
    space.cover(text, 420);
    space.cover(text, 600);
    expect(space.height).toBe(600);
    space.cover(text, 380);
    expect(space.height).toBe(380);
  });
});
