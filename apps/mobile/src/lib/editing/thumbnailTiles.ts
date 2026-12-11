// Which thumbnails the touch timeline draws along a clip (decision record
// 0049): one tile per thumbnail width, only those on screen, each showing the
// moment of the file under its left edge. Like the desktop's filmstrip, times
// are rounded to a step that depends on the zoom, so sliding and pinching
// reuse the thumbnails already made instead of asking for new ones.

import type { ClipView } from "$desktop/api/types";
import { fastestSpeedOf, sourceTicksAt } from "$desktop/time/clipSourceTime";
import { TICKS_PER_SECOND } from "$desktop/time/ticks";

/** Thumbnail times snap to multiples of these steps (seconds of the file). */
const TIME_STEPS_IN_SECONDS = [0.1, 0.25, 0.5, 1, 2, 5, 10, 30, 60, 300];
/** The narrowest and widest proportions a tile takes (a very tall or wide video gets cropped tiles). */
const NARROWEST_TILE_PROPORTION = 0.5;
const WIDEST_TILE_PROPORTION = 2.4;

/** One thumbnail to draw. */
export interface ThumbnailTile {
  /** Its left edge, in pixels from the clip's left edge. */
  offsetInPixels: number;
  /** The moment of the file it shows. */
  sourceTimeTicks: number;
}

/** What decides a clip's tiles. */
export interface TileLayout {
  /** The clip's width on screen, in pixels. */
  clipWidthInPixels: number;
  /** How much of it is on screen: from `visibleStartInPixels` (from the clip's left edge), `visibleWidthInPixels` wide. */
  visibleStartInPixels: number;
  visibleWidthInPixels: number;
  pixelsPerSecond: number;
  tileWidthInPixels: number;
  /**
   * The time in the clip at its drawn left edge: 0, or what a start being
   * trimmed has cut so far (negative while it grows).
   */
  firstTicksInClip?: number;
}

/** A tile's width for a strip `heightInPixels` tall and a picture of these proportions (width / height). */
export function tileWidthFor(heightInPixels: number, aspectRatio: number): number {
  const proportion = Math.min(Math.max(aspectRatio, NARROWEST_TILE_PROPORTION), WIDEST_TILE_PROPORTION);
  return Math.max(16, Math.round(heightInPixels * proportion));
}

/**
 * The tiles of `clip` on screen. A clip played backwards or along a speed
 * curve reads its moments from the back end's map (`sourceTicksAt`); a
 * picture or a freeze frame shows the one moment it holds.
 */
export function thumbnailTilesOf(
  clip: Pick<ClipView, "sourceStartTicks" | "sourceEndTicks" | "speed" | "speedCurve" | "sourceTimeMap" | "kind">,
  layout: TileLayout,
): ThumbnailTile[] {
  const { clipWidthInPixels, visibleStartInPixels, visibleWidthInPixels, pixelsPerSecond, tileWidthInPixels } = layout;
  const firstTicksInClip = layout.firstTicksInClip ?? 0;
  if (clipWidthInPixels <= 0 || visibleWidthInPixels <= 0 || pixelsPerSecond <= 0 || tileWidthInPixels <= 0) {
    return [];
  }
  const sourceStart = clip.sourceStartTicks ?? 0;
  const sourceEnd = clip.sourceEndTicks ?? sourceStart;
  const first = Math.max(0, Math.floor(visibleStartInPixels / tileWidthInPixels));
  const last = Math.min(
    Math.ceil(clipWidthInPixels / tileWidthInPixels),
    Math.ceil((visibleStartInPixels + visibleWidthInPixels) / tileWidthInPixels),
  );
  const secondsPerTile = (tileWidthInPixels / pixelsPerSecond) * Math.abs(fastestSpeedOf(clip));
  const step = TIME_STEPS_IN_SECONDS.find((candidate) => candidate >= secondsPerTile) ?? 300;
  const tiles: ThumbnailTile[] = [];
  for (let index = first; index < last; index += 1) {
    const offsetInPixels = index * tileWidthInPixels;
    let sourceTimeTicks = sourceStart;
    if (clip.kind !== "freezeFrame" && clip.kind !== "image") {
      const timeInClipTicks = firstTicksInClip + (offsetInPixels / pixelsPerSecond) * TICKS_PER_SECOND;
      const sourceSeconds = sourceTicksAt(clip, timeInClipTicks) / TICKS_PER_SECOND;
      const rounded = Math.round(Math.round(sourceSeconds / step) * step * TICKS_PER_SECOND);
      sourceTimeTicks = Math.min(Math.max(0, rounded), Math.max(0, sourceEnd - 1));
    }
    tiles.push({ offsetInPixels, sourceTimeTicks });
  }
  return tiles;
}
