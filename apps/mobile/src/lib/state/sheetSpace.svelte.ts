// How much of the screen the open sheets cover (decision record 0145): the
// editor shrinks its preview above them, so a change shows while it is made.

import { SvelteMap } from "svelte/reactivity";

/** What each open sheet covers: one can open over another, which is still there once it closes. */
export class SheetSpace {
  private readonly heights = new SvelteMap<symbol, number>();

  /** The height of the tallest open sheet, in CSS pixels; 0 when none is open. */
  get height(): number {
    return Math.max(0, ...this.heights.values());
  }

  /** The open `sheet` covers `height` CSS pixels now; 0 for one that does not act on the preview. */
  cover(sheet: symbol, height: number): void {
    this.heights.set(sheet, height);
  }

  /** `sheet` closed. */
  close(sheet: symbol): void {
    this.heights.delete(sheet);
  }
}

export const sheetSpace = new SheetSpace();

/** The empty space left between the preview and the sheet, in CSS pixels. */
export const GAP_ABOVE_SHEET = 12;

/** What an open sheet leaves of the preview at least, in CSS pixels. */
export const SMALLEST_PREVIEW_HEIGHT = 160;

/**
 * How much shorter the preview gets, so that a sheet of `sheetHeight` pixels
 * does not cover it: `preview` is where it stands with no sheet open,
 * `minimumHeight` what is left of it at least.
 */
export function previewCover(
  sheetHeight: number,
  screenHeight: number,
  preview: { top: number; bottom: number },
  minimumHeight: number,
): number {
  if (sheetHeight <= 0) {
    return 0;
  }
  const covered = preview.bottom + GAP_ABOVE_SHEET - (screenHeight - sheetHeight);
  const largest = preview.bottom - preview.top - minimumHeight;
  return Math.max(0, Math.min(covered, largest));
}
