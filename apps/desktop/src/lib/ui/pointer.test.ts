import { describe, expect, it } from "vitest";

import { pointerOffsetX, pointerOffsetY } from "./pointer";

/** An element 200 × 100 pixels from the page's corner, in the interface's own pixels, shown at `zoom`. */
function elementShownAt(zoom: number | undefined): Element {
  const shownAt = zoom ?? 1;
  return {
    currentCSSZoom: zoom,
    getBoundingClientRect: () => ({ left: 200 * shownAt, top: 100 * shownAt }),
  } as unknown as Element;
}

describe("the pointer over an element", () => {
  it.each([0.8, 1, 1.5])("is at the same place of it whatever the interface size (%d)", (zoom) => {
    const element = elementShownAt(zoom);
    // On the screen, 30 pixels right and 12 down of the element's corner once zoomed.
    expect(pointerOffsetX(230 * zoom, element)).toBeCloseTo(30);
    expect(pointerOffsetY(112 * zoom, element)).toBeCloseTo(12);
  });

  it("counts a web view that does not say its zoom as not zoomed", () => {
    expect(pointerOffsetX(230, elementShownAt(undefined))).toBe(30);
  });
});
