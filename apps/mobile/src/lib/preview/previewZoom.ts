// The preview seen closer (decision record 0149): two fingers zoom into the
// picture while a box to blur is drawn, so that it is placed on a small face.
// Nothing of the project changes: only the part of the canvas the preview shows
// does. Points come in CSS pixels from the preview's top left corner, places on
// the picture in canvas pixels. Pure functions, tested without a screen.

import type { Point } from "$desktop/blur/sourceMapping";

/** How much larger than whole the picture is shown, and the canvas pixel in the preview's middle. */
export interface PreviewZoom {
  scale: number;
  centre: Point;
}

export interface Size {
  width: number;
  height: number;
}

/** Two fingers on the preview: the point halfway between them, and how far apart they are. */
export interface Pinch {
  middle: Point;
  distance: number;
}

export const LARGEST_ZOOM = 8;
/** What the zoom button goes through, before the whole picture again. */
const ZOOM_STEPS = [2, 4];
/** A zoom this close to the whole picture is the whole picture. */
const WHOLE_PICTURE_REACH = 1.04;

/** CSS pixels per canvas pixel when the whole canvas is fitted in the preview. */
export function fittedScale(area: Size, canvas: Size): number {
  return Math.min(area.width / canvas.width, area.height / canvas.height);
}

/** The part of the canvas the whole preview area covers, bars beside the picture included: an SVG's `viewBox`. */
export function shownPart(zoom: PreviewZoom | null, area: Size, canvas: Size): Size & { left: number; top: number } {
  const scale = fittedScale(area, canvas) * (zoom?.scale ?? 1);
  const { x, y } = zoom?.centre ?? middleOf(canvas);
  const width = area.width / scale;
  const height = area.height / scale;
  return { left: x - width / 2, top: y - height / 2, width, height };
}

/** The CSS transform that shows `zoom` on a picture fitted in the area, from the area's middle. */
export function pictureTransform(zoom: PreviewZoom | null, area: Size, canvas: Size): string | null {
  if (!zoom) {
    return null;
  }
  const scale = fittedScale(area, canvas) * zoom.scale;
  const middle = middleOf(canvas);
  return `translate(${(middle.x - zoom.centre.x) * scale}px, ${(middle.y - zoom.centre.y) * scale}px) scale(${zoom.scale})`;
}

/**
 * The zoom once two fingers went from `before` to `now`: what was between them
 * stays between them. The same distance only moves the picture.
 */
export function zoomAfterPinch(
  start: PreviewZoom | null,
  area: Size,
  canvas: Size,
  before: Pinch,
  now: Pinch,
): PreviewZoom | null {
  const startScale = start?.scale ?? 1;
  const scale = clamp(before.distance > 0 ? (startScale * now.distance) / before.distance : startScale, 1, LARGEST_ZOOM);
  const fitted = fittedScale(area, canvas);
  const middle = middleOf(area);
  const from = start?.centre ?? middleOf(canvas);
  const held = {
    x: from.x + (before.middle.x - middle.x) / (fitted * startScale),
    y: from.y + (before.middle.y - middle.y) / (fitted * startScale),
  };
  const centre = {
    x: held.x - (now.middle.x - middle.x) / (fitted * scale),
    y: held.y - (now.middle.y - middle.y) / (fitted * scale),
  };
  return keptOnPicture({ scale, centre }, area, canvas);
}

/** The next step of the zoom button, on `centre`: closer, then the whole picture again. */
export function nextZoomStep(zoom: PreviewZoom | null, area: Size, canvas: Size, centre: Point): PreviewZoom | null {
  const current = zoom?.scale ?? 1;
  const scale = ZOOM_STEPS.find((step) => step > current * WHOLE_PICTURE_REACH);
  return scale === undefined ? null : keptOnPicture({ scale, centre }, area, canvas);
}

/** `zoom` moved so that the preview shows no more bars than it must; `null` for the whole picture. */
function keptOnPicture({ scale, centre }: PreviewZoom, area: Size, canvas: Size): PreviewZoom | null {
  if (scale < WHOLE_PICTURE_REACH) {
    return null;
  }
  const shown = fittedScale(area, canvas) * scale;
  const kept = (wanted: number, areaSide: number, canvasSide: number): number => {
    const half = areaSide / shown / 2;
    return half * 2 >= canvasSide ? canvasSide / 2 : clamp(wanted, half, canvasSide - half);
  };
  return {
    scale,
    centre: { x: kept(centre.x, area.width, canvas.width), y: kept(centre.y, area.height, canvas.height) },
  };
}

function middleOf({ width, height }: Size): Point {
  return { x: width / 2, y: height / 2 };
}

function clamp(value: number, smallest: number, largest: number): number {
  return Math.min(largest, Math.max(smallest, value));
}
