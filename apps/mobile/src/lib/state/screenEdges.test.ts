import { describe, expect, it } from "vitest";

import { parseEdgeHeights } from "./screenEdges";

describe("the heights Android gives", () => {
  it("are the status bar, the navigation bar and the keyboard", () => {
    expect(parseEdgeHeights("52 24 0")).toEqual({ top: 52, bottom: 24, keyboard: 0 });
    expect(parseEdgeHeights("52 24 336")).toEqual({ top: 52, bottom: 24, keyboard: 336 });
  });

  it("cover nothing on a computer, or when they cannot be read", () => {
    const nothing = { top: 0, bottom: 0, keyboard: 0 };
    expect(parseEdgeHeights(undefined)).toEqual(nothing);
    expect(parseEdgeHeights("")).toEqual(nothing);
    expect(parseEdgeHeights("wide -3 NaN")).toEqual(nothing);
  });
});
