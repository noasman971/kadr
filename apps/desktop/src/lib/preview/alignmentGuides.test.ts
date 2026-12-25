import { describe, expect, it } from "vitest";

import { alignmentOf, boundsOf, guideNames, type Bounds } from "./alignmentGuides";

const CANVAS = { width: 1000, height: 2000 };
const REACH = { x: 10, y: 10 };

/** A `width` × `height` rectangle around (`x`, `y`). */
function around(x: number, y: number, width: number, height: number): Bounds {
  return { left: x - width / 2, top: y - height / 2, right: x + width / 2, bottom: y + height / 2 };
}

describe("the alignment guides", () => {
  it("land on the middle of the canvas, with a line across it", () => {
    const alignment = alignmentOf(around(493, 600, 200, 100), CANVAS, [], REACH, "all");
    expect(alignment.moved).toEqual({ x: 7, y: 0 });
    expect(alignment.guides).toEqual([{ direction: "upright", at: 500, from: 0, to: 2000 }]);
  });

  it("leave alone what is farther than their reach", () => {
    expect(alignmentOf(around(480, 600, 200, 100), CANVAS, [], REACH, "all")).toEqual({ moved: { x: 0, y: 0 }, guides: [] });
  });

  it("land on the canvas's edges, unless only the middle counts", () => {
    const moving = around(106, 600, 200, 100);
    expect(alignmentOf(moving, CANVAS, [], REACH, "all").moved.x).toBe(-6);
    expect(alignmentOf(moving, CANVAS, [], REACH, "middle").moved.x).toBe(0);
  });

  it("show only the middle for a picture filling the canvas", () => {
    const alignment = alignmentOf(around(500, 1000, 1000, 2000), CANVAS, [], REACH, "all");
    expect(guideNames(alignment.guides)).toEqual(["upright 500", "level 1000"]);
  });

  it("land in line with another title, with a line joining both", () => {
    const other = around(300, 400, 200, 80);
    const alignment = alignmentOf(around(255, 900, 100, 60), CANVAS, [other], REACH, "all");
    expect(alignment.moved.x).toBe(-5);
    expect(alignment.guides).toEqual([{ direction: "upright", at: 200, from: 360, to: 930 }]);
  });

  it("choose the closest line", () => {
    const other = around(494, 400, 100, 80);
    expect(alignmentOf(around(495, 900, 60, 60), CANVAS, [other], REACH, "all").moved.x).toBe(-1);
  });
});

describe("the rectangle around a picture", () => {
  it("holds a turned picture whole", () => {
    // A quarter turn clockwise around the origin.
    expect(boundsOf([0, 1, -1, 0, 500, 100], 200, 50)).toEqual({ left: 450, top: 100, right: 500, bottom: 300 });
  });
});
