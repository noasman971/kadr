import { describe, expect, it } from "vitest";

import { TICKS_PER_SECOND } from "$desktop/time/ticks";

import { thumbnailTilesOf, tileWidthFor, type TileLayout } from "./thumbnailTiles";

const SECOND = TICKS_PER_SECOND;

/** A forward clip of `seconds`, from `startSeconds` of its file, at `speed`. */
function clip(seconds: number, startSeconds = 0, speed = 1) {
  return {
    kind: "video" as const,
    sourceStartTicks: startSeconds * SECOND,
    sourceEndTicks: (startSeconds + seconds * speed) * SECOND,
    speed,
    speedCurve: null,
    sourceTimeMap: null,
  };
}

/** A clip `seconds` long at `pixelsPerSecond`, all of it on screen, with tiles `tileWidth` wide. */
function wholeClip(seconds: number, pixelsPerSecond: number, tileWidth: number): TileLayout {
  return {
    clipWidthInPixels: seconds * pixelsPerSecond,
    visibleStartInPixels: 0,
    visibleWidthInPixels: seconds * pixelsPerSecond,
    pixelsPerSecond,
    tileWidthInPixels: tileWidth,
  };
}

describe("the touch timeline's thumbnail tiles", () => {
  it("are as wide as the picture's proportions say, within limits", () => {
    expect(tileWidthFor(80, 16 / 9)).toBe(142);
    expect(tileWidthFor(80, 9 / 16)).toBe(45);
    // A panorama and a very tall picture get cropped tiles.
    expect(tileWidthFor(80, 4)).toBe(192);
    expect(tileWidthFor(80, 0.2)).toBe(40);
  });

  it("show the moment of the file under their left edge, rounded to the zoom's step", () => {
    // 60 px a second, 45 px tiles: 0.75 s a tile, rounded to whole seconds.
    const tiles = thumbnailTilesOf(clip(4, 10), wholeClip(4, 60, 45));
    expect(tiles.map((tile) => tile.offsetInPixels)).toEqual([0, 45, 90, 135, 180, 225]);
    expect(tiles.slice(0, 5).map((tile) => tile.sourceTimeTicks / SECOND)).toEqual([10, 11, 12, 12, 13]);
    // The last rounds to the clip's end, and stays just inside it.
    expect(tiles[5]?.sourceTimeTicks).toBe(14 * SECOND - 1);
  });

  it("only cover the part of the clip on screen", () => {
    const layout = { ...wholeClip(10, 60, 45), visibleStartInPixels: 200, visibleWidthInPixels: 100 };
    const tiles = thumbnailTilesOf(clip(10), layout);
    expect(tiles.map((tile) => tile.offsetInPixels)).toEqual([180, 225, 270]);
  });

  it("follow the clip's speed, and stay inside its file", () => {
    const tiles = thumbnailTilesOf(clip(2, 0, 2), wholeClip(2, 60, 60));
    expect(tiles.map((tile) => tile.sourceTimeTicks / SECOND)).toEqual([0, 2]);
    // A clip ending at its file's end never asks past it.
    const last = thumbnailTilesOf(clip(1, 0), wholeClip(1, 600, 590)).at(-1);
    expect(last?.sourceTimeTicks).toBeLessThan(SECOND);
  });

  it("start later in the clip when its start is being trimmed", () => {
    const tiles = thumbnailTilesOf(clip(4), { ...wholeClip(2, 60, 60), firstTicksInClip: 2 * SECOND });
    expect(tiles.map((tile) => tile.sourceTimeTicks / SECOND)).toEqual([2, 3]);
  });

  it("read a reversed clip's moments from its map", () => {
    const reversed = { ...clip(2), sourceTimeMap: [[0, 2 * SECOND], [2 * SECOND, 0]] as Array<[number, number]> };
    const tiles = thumbnailTilesOf(reversed, wholeClip(2, 60, 60));
    // Its first moment is its range's last, just inside it.
    expect(tiles.map((tile) => tile.sourceTimeTicks)).toEqual([2 * SECOND - 1, SECOND]);
  });

  it("are none when nothing is on screen", () => {
    expect(thumbnailTilesOf(clip(2), { ...wholeClip(2, 60, 45), visibleWidthInPixels: 0 })).toEqual([]);
  });
});
