// Moving, resizing and turning a title or a clip's picture on the preview with
// the mouse (decision record 0159). The values are the clip's own, as
// `setClipValues` takes them; points and guides are in canvas pixels. What is
// close to a guide, to a quarter turn or to its own size lands on it: Ctrl lets
// it pass. Pure functions, tested without a screen.

import type { Point } from "../blur/sourceMapping";
import { alignmentOf, type AlignmentGuide, type Bounds } from "./alignmentGuides";
import { elementUnder, type PlacedPicture } from "./canvasElements";
import { pictureCentre, type PictureValues } from "./pictureGestures";

/** How small and how large the inspector's *Scale* field makes a picture. */
export const SMALLEST_SCALE_IN_PERCENT = 1;
export const LARGEST_SCALE_IN_PERCENT = 1000;
/** How far the inspector's *Rotation* field turns a picture, either way. */
export const LARGEST_ROTATION_IN_DEGREES = 360;

/** What is moved this close to a guide (pixels of the screen) lands on it. */
const GUIDE_REACH_ON_SCREEN = 6;
/** A corner this close to where it is at the picture's own size (pixels of the screen) lands there. */
const OWN_SIZE_REACH_ON_SCREEN = 4;
/** A turn this close to a quarter turn lands on it. */
const QUARTER_TURN_REACH_IN_DEGREES = 3;
/** What Shift turns by. */
const TURN_STEP_IN_DEGREES = 15;
/** At least this much of a picture stays on the canvas (pixels of the screen), to be taken again. */
const KEPT_IN_SIGHT_ON_SCREEN = 16;
/** An edge this close to the canvas's (canvas pixels) is on it: a fitted picture is rounded. */
const ON_EDGE = 1;

/** The keys held during the gesture. */
export interface PlacingKeys {
  /** Ctrl, or Alt as on the timeline: nothing holds what is moved. */
  isFree: boolean;
  /** Shift: one direction only, or turns by steps. */
  isSteady: boolean;
}

/** Where a gesture starts from. */
export interface PlacingStart {
  picture: PlacedPicture;
  values: PictureValues;
  canvas: { width: number; height: number };
  /** The places of what else shows at this moment, to line up with. */
  neighbours: Bounds[];
  /** Screen pixels per canvas pixel. */
  screenScale: number;
}

/** Where the gesture leaves the picture, and the guides it is on. */
export interface Placement {
  values: PictureValues;
  guides: AlignmentGuide[];
}

/**
 * The picture moved by `moved` canvas pixels, landing on the guides close to its
 * own place: a title that floats, or slides in at that moment, is drawn beside it.
 */
export function movedPlacement(start: PlacingStart, moved: Point, keys: PlacingKeys): Placement {
  const { values, picture, canvas, neighbours, screenScale } = start;
  const by = keys.isSteady ? alongOneDirection(moved) : moved;
  const wanted = keptInSight(start, by);
  if (keys.isFree) {
    return { values: withPosition(values, wanted), guides: [] };
  }
  const reach = GUIDE_REACH_ON_SCREEN / screenScale;
  const alignment = alignmentOf(
    movedBounds(picture.resting, wanted),
    canvas,
    neighbours,
    // The direction Shift holds back does not move, not even onto a guide.
    { x: keys.isSteady && by.x === 0 ? 0 : reach, y: keys.isSteady && by.y === 0 ? 0 : reach },
    values.rotation % 90 === 0 ? "all" : "middle",
  );
  const landed = { x: wanted.x + alignment.moved.x, y: wanted.y + alignment.moved.y };
  return { values: withPosition(values, landed), guides: alignment.guides };
}

/** The picture resized around its middle by a corner dragged from `from` to `to`, its proportions kept. */
export function resizedPlacement(start: PlacingStart, from: Point, to: Point, keys: PlacingKeys): Placement {
  const centre = centreOf(start);
  const distanceAtStart = Math.max(distanceBetween(centre, from), 1 / start.screenScale);
  const scale = (start.values.scale * distanceBetween(centre, to)) / distanceAtStart;
  const fromOwnSize = (Math.abs(scale - 1) / start.values.scale) * distanceAtStart * start.screenScale;
  const landed = !keys.isFree && fromOwnSize <= OWN_SIZE_REACH_ON_SCREEN ? 1 : scale;
  const kept = Math.min(Math.max(landed, SMALLEST_SCALE_IN_PERCENT / 100), LARGEST_SCALE_IN_PERCENT / 100);
  return { values: { ...start.values, scale: kept }, guides: [] };
}

/** The picture turned by `degrees` (clockwise) from where the gesture took it. */
export function turnedPlacement(start: PlacingStart, degrees: number, keys: PlacingKeys): Placement {
  const wanted = start.values.rotation + degrees;
  const step = keys.isSteady ? TURN_STEP_IN_DEGREES : 90;
  const nearest = Math.round(wanted / step) * step;
  const isHeld = !keys.isFree && (keys.isSteady || Math.abs(wanted - nearest) <= QUARTER_TURN_REACH_IN_DEGREES);
  return { values: { ...start.values, rotation: withinOneTurn(isHeld ? nearest : wanted) }, guides: [] };
}

/**
 * How far a pointer going from `from` to `to` turns around the picture's middle,
 * in degrees clockwise, from −180 to 180: added up move after move, so that the
 * picture can go round.
 */
export function turnAround(start: PlacingStart, from: Point, to: Point): number {
  const centre = centreOf(start);
  const directionOf = (point: Point): number => (Math.atan2(point.y - centre.y, point.x - centre.x) * 180) / Math.PI;
  return ((((directionOf(to) - directionOf(from)) % 360) + 540) % 360) - 180;
}

/**
 * What a press on `point` holds: the top element there, unless it lies on the
 * selected one and is not smaller. A title is taken off the video selected under
 * it, and a selected title from under a frame that covers the whole canvas.
 */
export function elementHeldAt(
  elements: PlacedPicture[],
  selectedClipId: number | null,
  point: Point,
  reach: number,
): PlacedPicture | null {
  const top = topElementAt(elements, point, reach);
  const selected = elements.find((element) => element.clipId === selectedClipId);
  if (!selected || !elementUnder([selected], point, reach)) {
    return top;
  }
  return top && areaOf(top) < areaOf(selected) ? top : selected;
}

/** The top element under `point`; beside everything, one less than `reach` canvas pixels away (titles are thin). */
export function topElementAt(elements: PlacedPicture[], point: Point, reach: number): PlacedPicture | null {
  return elementUnder(elements, point, 0) ?? elementUnder(elements, point, reach);
}

/**
 * Whether a clip around `bounds` goes from one side of the canvas to the other, as
 * the video behind everything does: a press on it is often one that missed a title.
 */
export function reachesAcross(bounds: Bounds, canvas: { width: number; height: number }): boolean {
  const reaches = (start: number, end: number, length: number): boolean => start <= ON_EDGE && end >= length - ON_EDGE;
  return reaches(bounds.left, bounds.right, canvas.width) || reaches(bounds.top, bounds.bottom, canvas.height);
}

/** `bounds` moved by `by`. */
export function movedBounds(bounds: Bounds, by: Point): Bounds {
  return { left: bounds.left + by.x, top: bounds.top + by.y, right: bounds.right + by.x, bottom: bounds.bottom + by.y };
}

function centreOf({ picture }: PlacingStart): Point {
  return pictureCentre(picture.matrix, picture.width, picture.height);
}

function withPosition(values: PictureValues, moved: Point): PictureValues {
  return { ...values, positionX: values.positionX + moved.x, positionY: values.positionY + moved.y };
}

/** `moved` along the direction it goes most. */
function alongOneDirection(moved: Point): Point {
  return Math.abs(moved.x) >= Math.abs(moved.y) ? { x: moved.x, y: 0 } : { x: 0, y: moved.y };
}

/** `moved`, held back so that the picture cannot be lost off the canvas (one already there may stay). */
function keptInSight({ picture, canvas, screenScale }: PlacingStart, moved: Point): Point {
  const bounds = picture.resting;
  const margin = KEPT_IN_SIGHT_ON_SCREEN / screenScale;
  const keptOnAxis = (by: number, start: number, end: number, length: number): number => {
    const shown = Math.min(margin, end - start);
    const smallest = Math.min(shown - end, 0);
    const largest = Math.max(length - shown - start, 0);
    return Math.min(Math.max(by, smallest), largest);
  };
  return {
    x: keptOnAxis(moved.x, bounds.left, bounds.right, canvas.width),
    y: keptOnAxis(moved.y, bounds.top, bounds.bottom, canvas.height),
  };
}

/** `degrees` as the inspector's field takes them: the same place, less than a turn and a bit away. */
function withinOneTurn(degrees: number): number {
  return Math.abs(degrees) > LARGEST_ROTATION_IN_DEGREES ? degrees % 360 : degrees;
}

function areaOf({ matrix, width, height }: PlacedPicture): number {
  return Math.abs(matrix[0] * matrix[3] - matrix[1] * matrix[2]) * width * height;
}

function distanceBetween(first: Point, second: Point): number {
  return Math.hypot(second.x - first.x, second.y - first.y);
}
