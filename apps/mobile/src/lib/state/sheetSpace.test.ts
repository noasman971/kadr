// The preview's place above an open sheet (decision record 0145).

import { describe, expect, it } from "vitest";

import { previewCover } from "./sheetSpace.svelte";

const SCREEN = 900;
const PREVIEW = { top: 80, bottom: 620 };

describe("the preview above a sheet", () => {
  it("keeps its whole height with no sheet, or one below it", () => {
    expect(previewCover(0, SCREEN, PREVIEW, 160)).toBe(0);
    expect(previewCover(250, SCREEN, PREVIEW, 160)).toBe(0);
  });

  it("ends where the sheet starts", () => {
    // A 450-pixel sheet starts at 450: the preview gives up 620 - 450.
    expect(previewCover(450, SCREEN, PREVIEW, 160)).toBe(170);
  });

  it("never gets smaller than its minimum", () => {
    expect(previewCover(850, SCREEN, PREVIEW, 160)).toBe(540 - 160);
  });
});
