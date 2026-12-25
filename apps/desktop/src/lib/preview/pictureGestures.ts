// Moving, resizing and turning a clip's picture on the preview, with fingers
// (phase 9l for titles, decision record 0150) or the mouse (decision record 0159),
// whose own rules are in `mousePlacing.ts`. One finger moves it, two pinch
// it larger or smaller (and, where asked, turn it). Points are the canvas's
// pixels; the values are the clip's own (`positionX`, `positionY` in pixels
// from the canvas centre, `scale` a multiplier, `rotation` degrees clockwise),
// as `setClipValues` takes them. Pure functions, tested without a screen.

import type { ClipValueName, ClipView } from "../api/types";
import { applyMatrix, type AffineMatrix, type Point } from "../blur/sourceMapping";
import { valueAt } from "../keyframes/keyframes";

/** A picture's place on the canvas, in the clip's own values. */
export interface PictureValues {
  positionX: number;
  positionY: number;
  scale: number;
  rotation: number;
}

/** How small and how large a pinch makes a picture. */
export const SMALLEST_PINCHED_SCALE = 0.1;
export const LARGEST_PINCHED_SCALE = 10;
/** A change smaller than this is no change (the values are floats). */
const NO_CHANGE = 1e-3;
/** A turn this close to upright (or a quarter turn) lands on it: fingers that pinch also turn a little. */
export const ROTATION_SNAP_IN_DEGREES = 5;
/** What one press of an arrow key turns and resizes by. */
const KEY_TURN_IN_DEGREES = 5;
const KEY_SCALE_FACTOR = 1.05;

/** `clip`'s values at timeline moment `timelineTicks` (animated values where they are then). */
export function pictureValuesAt(clip: ClipView, timelineTicks: number): PictureValues {
  const offset = Math.min(Math.max(0, timelineTicks - clip.startTicks), clip.durationTicks);
  return {
    positionX: valueAt(clip.positionX, offset),
    positionY: valueAt(clip.positionY, offset),
    scale: valueAt(clip.scale, offset),
    rotation: valueAt(clip.rotation, offset),
  };
}

/**
 * The values once one finger moved the picture by `moved` canvas pixels: its
 * centre follows the finger, kept on the canvas (`canvasWidth` ×
 * `canvasHeight`), so it cannot be lost off the edge.
 */
export function valuesAfterMove(start: PictureValues, moved: Point, canvasWidth: number, canvasHeight: number): PictureValues {
  return {
    ...start,
    positionX: clamp(start.positionX + moved.x, -canvasWidth / 2, canvasWidth / 2),
    positionY: clamp(start.positionY + moved.y, -canvasHeight / 2, canvasHeight / 2),
  };
}

/**
 * The values once two fingers went from `startFingers` to `fingers`: the
 * picture grows as the distance between them does, within the pinch's bounds,
 * and turns as the line between them does when `turns`.
 */
export function valuesAfterPinch(
  start: PictureValues,
  startFingers: [Point, Point],
  fingers: [Point, Point],
  turns: boolean,
): PictureValues {
  const distanceAtStart = distance(startFingers);
  const scale =
    distanceAtStart > 0
      ? clamp((start.scale * distance(fingers)) / distanceAtStart, SMALLEST_PINCHED_SCALE, LARGEST_PINCHED_SCALE)
      : start.scale;
  const rotation = turns
    ? snappedRotation(start.rotation + angleBetween(angleInDegrees(startFingers), angleInDegrees(fingers)))
    : start.rotation;
  return { ...start, scale, rotation };
}

/** The values after an arrow key: up and down resize, right and left turn; `null` for any other key. */
export function valuesAfterKey(start: PictureValues, key: string): PictureValues | null {
  const resizedBy = (factor: number): PictureValues => ({
    ...start,
    scale: clamp(start.scale * factor, SMALLEST_PINCHED_SCALE, LARGEST_PINCHED_SCALE),
  });
  switch (key) {
    case "ArrowUp":
      return resizedBy(KEY_SCALE_FACTOR);
    case "ArrowDown":
      return resizedBy(1 / KEY_SCALE_FACTOR);
    case "ArrowRight":
      return { ...start, rotation: start.rotation + KEY_TURN_IN_DEGREES };
    case "ArrowLeft":
      return { ...start, rotation: start.rotation - KEY_TURN_IN_DEGREES };
    default:
      return null;
  }
}

/** `degrees`, put on the nearest quarter turn when within `ROTATION_SNAP_IN_DEGREES` of it. */
export function snappedRotation(degrees: number): number {
  const quarter = Math.round(degrees / 90) * 90;
  return Math.abs(degrees - quarter) <= ROTATION_SNAP_IN_DEGREES ? quarter : degrees;
}

/** The values that differ between `before` and `after`, as `setClipValues` takes them. */
export function changedValues(before: PictureValues, after: PictureValues): Array<{ value: ClipValueName; amount: number }> {
  const names: Array<keyof PictureValues & ClipValueName> = ["positionX", "positionY", "scale", "rotation"];
  return names
    .filter((name) => Math.abs(after[name] - before[name]) > NO_CHANGE)
    .map((name) => ({ value: name, amount: roundedValue(name, after[name]) }));
}

/**
 * Where the picture of `pictureToCanvas` (drawn with `before`) is drawn with
 * `after`: moved by the change of position, and scaled and turned around its
 * centre `centre` (canvas pixels), as the renderer places a clip's picture
 * around its own centre. The box follows the fingers before the edit is sent.
 */
export function matrixAfterChange(
  pictureToCanvas: AffineMatrix,
  centre: Point,
  before: PictureValues,
  after: PictureValues,
): AffineMatrix {
  const factor = before.scale > 0 ? after.scale / before.scale : 1;
  const turn = ((after.rotation - before.rotation) * Math.PI) / 180;
  const cosine = Math.cos(turn) * factor;
  const sine = Math.sin(turn) * factor;
  const movedCentre = {
    x: centre.x + after.positionX - before.positionX,
    y: centre.y + after.positionY - before.positionY,
  };
  // canvas' = movedCentre + R·S·(canvas − centre)
  const change: AffineMatrix = [
    cosine,
    sine,
    -sine,
    cosine,
    movedCentre.x - (cosine * centre.x - sine * centre.y),
    movedCentre.y - (sine * centre.x + cosine * centre.y),
  ];
  return multiply(change, pictureToCanvas);
}

/** The canvas point at the middle of the `width` × `height` picture of `pictureToCanvas`. */
export function pictureCentre(pictureToCanvas: AffineMatrix, width: number, height: number): Point {
  return applyMatrix(pictureToCanvas, { x: width / 2, y: height / 2 });
}

/** Whether canvas point `point` is on the `width` × `height` picture of `pictureToCanvas`, grown by `margin` picture pixels. */
export function isOnPicture(pictureToCanvas: AffineMatrix, width: number, height: number, point: Point, margin: number): boolean {
  const [a, b, c, d, e, f] = pictureToCanvas;
  const determinant = a * d - b * c;
  if (Math.abs(determinant) < 1e-9) {
    return false;
  }
  const x = (d * (point.x - e) - c * (point.y - f)) / determinant;
  const y = (-b * (point.x - e) + a * (point.y - f)) / determinant;
  return x >= -margin && x <= width + margin && y >= -margin && y <= height + margin;
}

/** `first` after `second`: the matrix applying `second`, then `first`. */
function multiply(first: AffineMatrix, second: AffineMatrix): AffineMatrix {
  const [a1, b1, c1, d1, e1, f1] = first;
  const [a2, b2, c2, d2, e2, f2] = second;
  return [
    a1 * a2 + c1 * b2,
    b1 * a2 + d1 * b2,
    a1 * c2 + c1 * d2,
    b1 * c2 + d1 * d2,
    a1 * e2 + c1 * f2 + e1,
    b1 * e2 + d1 * f2 + f1,
  ];
}

/** Positions and turns to the tenth, scales to the thousandth: what a finger can mean. */
function roundedValue(name: keyof PictureValues, value: number): number {
  const steps = name === "scale" ? 1000 : 10;
  return Math.round(value * steps) / steps;
}

function distance([first, second]: [Point, Point]): number {
  return Math.hypot(second.x - first.x, second.y - first.y);
}

/** The direction from the first finger to the second, in degrees clockwise (the screen's y goes down). */
function angleInDegrees([first, second]: [Point, Point]): number {
  return (Math.atan2(second.y - first.y, second.x - first.x) * 180) / Math.PI;
}

/** How far the direction turned from `from` to `to`, between −180 and 180 degrees (fingers crossing the left of the screen). */
function angleBetween(from: number, to: number): number {
  const turn = (((to - from) % 360) + 540) % 360 - 180;
  return turn;
}

function clamp(value: number, minimum: number, maximum: number): number {
  return Math.min(Math.max(value, minimum), maximum);
}
