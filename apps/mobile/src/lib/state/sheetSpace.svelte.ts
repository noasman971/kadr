// How much of the screen the open sheet covers (decision record 0145): the
// editor shrinks its preview above it, so a change shows while it is made.

/** The height of the sheet in front, in CSS pixels; 0 when none is open. */
export const sheetSpace = $state({ height: 0 });

/** The empty space left between the preview and the sheet, in CSS pixels. */
export const GAP_ABOVE_SHEET = 12;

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
