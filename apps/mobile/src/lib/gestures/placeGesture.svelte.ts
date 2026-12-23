// Fingers placing a title or a clip's picture on the preview (decision records
// 0150, 0153 and 0147): one moves it, two pinch and turn it, and one on the
// box's corner handle turns and resizes it around its middle. It lands on the
// alignment guides, upright, and at its own size, with a click under the finger
// each time, and holds on a guide until the finger is clearly further (decision
// record 0148). Nothing is sent while fingers move: the box is drawn from `matrix`
// until `settle`, once the edit was answered, and a gesture started before then
// goes on from where the last one left the picture (`startFrom`).

import type { AffineMatrix, Point } from "$desktop/blur/sourceMapping";

import { alignmentOf, boundsOf, guideNames, type AlignmentGuide, type Bounds } from "./alignmentGuides";
import { hapticLand } from "./haptics";
import { matrixAfterChange, pictureCentre, valuesAfterMove, valuesAfterPinch, type PictureValues } from "./pictureGestures";

/** A finger that moved less than this (CSS pixels) tapped. */
export const TAP_DISTANCE_IN_CSS_PIXELS = 8;
/** What is moved this close to a guide (CSS pixels) lands on it. */
const GUIDE_REACH_IN_CSS_PIXELS = 7;
/** What is on a guide stays there until the fingers are this far from it (CSS pixels). */
const GUIDE_HOLD_IN_CSS_PIXELS = 13;
/** A size this close to 1 lands on it. */
const OWN_SCALE_REACH = 0.03;

/** A title or a clip's visible picture on the canvas: `width` × `height` pixels drawn with `matrix`. */
export interface PlacedPicture {
  clipId: number;
  matrix: AffineMatrix;
  width: number;
  height: number;
}

/** What a gesture starts from. */
export interface PlaceStart {
  picture: PlacedPicture;
  values: PictureValues;
  canvas: { width: number; height: number };
  /** Screen pixels per canvas pixel. */
  screenScale: number;
}

/** Clip `clipId` goes from its values `before` to `after`. */
export interface Placing {
  clipId: number;
  before: PictureValues;
  after: PictureValues;
}

/** A picture left at a new place, whose edit is still to be sent and answered. */
export type Placed = { type: "placed" } & Placing;

/** What the last finger's lift means. */
export type PlaceResult = { type: "tapped" } | Placed;

interface Holding {
  start: PlaceStart;
  centre: Point;
  /** On the corner handle: the picture's middle is the other end of the pinch. */
  byHandle: boolean;
  /** Where each finger is now, in canvas pixels. */
  fingers: Map<number, Point>;
  /** Values and finger points the current count of fingers started from. */
  base: { values: PictureValues; points: Point[] };
  values: PictureValues;
  /** Where the first finger went down, in screen pixels, to tell a tap. */
  firstScreenPoint: Point;
  hasMoved: boolean;
  /** The places it is on, which clicked already. */
  landedOn: Set<string>;
}

export class PlaceGesture {
  /** The box while fingers move, and after they lift until `settle`. */
  matrix = $state.raw<AffineMatrix | null>(null);
  /** The guides the picture is on while fingers move it. */
  guides = $state.raw<AlignmentGuide[]>([]);
  /** What else shows at this moment, to line up with: it may come once the finger is down. */
  neighbours: Bounds[] = [];

  private holding = $state.raw<Holding | null>(null);
  /** Where the last gesture left the picture, until its edit is answered. */
  private left: { placed: Placed; picture: PlacedPicture } | null = null;

  constructor(private readonly click: () => void = hapticLand) {}

  get isHeld(): boolean {
    return this.holding !== null;
  }

  /** Whether fingers are moving the picture now: not while they only press it, nor once they lifted. */
  get isMoving(): boolean {
    return this.isHeld && this.matrix !== null;
  }

  /**
   * Where `picture` is drawn now. A title whose words changed under the finger
   * has another size than when the gesture took it: its middle stays the same.
   */
  matrixOf(picture: PlacedPicture): AffineMatrix {
    const matrix = this.matrix;
    const taken = this.holding?.start.picture ?? this.left?.picture;
    if (!matrix || !taken) {
      return matrix ?? picture.matrix;
    }
    const middle = pictureCentre(matrix, taken.width, taken.height);
    const now = pictureCentre(matrix, picture.width, picture.height);
    const [a, b, c, d, x, y] = matrix;
    return [a, b, c, d, x + middle.x - now.x, y + middle.y - now.y];
  }

  holds(pointerId: number): boolean {
    return this.holding?.fingers.has(pointerId) ?? false;
  }

  /** `start`, or where the last gesture left that picture while the project does not say so yet. */
  startFrom(start: PlaceStart): PlaceStart {
    const left = this.left;
    return left?.picture.clipId === start.picture.clipId ? { ...start, picture: left.picture, values: left.placed.after } : start;
  }

  /** The first finger went down on the picture, or on its corner handle. */
  begin(start: PlaceStart, pointerId: number, point: Point, screenPoint: Point, byHandle = false): void {
    const { matrix, width, height } = start.picture;
    this.neighbours = [];
    this.holding = {
      start,
      centre: pictureCentre(matrix, width, height),
      byHandle,
      fingers: new Map([[pointerId, point]]),
      base: { values: start.values, points: [point] },
      values: start.values,
      firstScreenPoint: screenPoint,
      hasMoved: false,
      landedOn: new Set(),
    };
    // Already centred, upright or at its own size: no click for staying there.
    this.holding.landedOn = new Set(this.landed(this.holding, start.values, { x: 0, y: 0 }).names);
  }

  /** Another finger went down: the gesture goes on from where the picture is now. */
  addFinger(pointerId: number, point: Point): void {
    if (this.holding && !this.holding.byHandle) {
      this.holding.fingers.set(pointerId, point);
      this.rebase(this.holding);
    }
  }

  /** A finger moved: what this places now, `null` while it may still be a tap. */
  move(pointerId: number, point: Point, screenPoint: Point): Placing | null {
    const holding = this.holding;
    if (!holding?.fingers.has(pointerId)) {
      return null;
    }
    holding.fingers.set(pointerId, point);
    const travelled = Math.hypot(screenPoint.x - holding.firstScreenPoint.x, screenPoint.y - holding.firstScreenPoint.y);
    holding.hasMoved = holding.hasMoved || travelled >= TAP_DISTANCE_IN_CSS_PIXELS || holding.fingers.size > 1;
    const followed = holding.hasMoved ? this.followedValues(holding) : null;
    if (!followed) {
      return null;
    }
    const landed = this.landed(holding, followed, reachOf(holding));
    if (landed.names.some((name) => !holding.landedOn.has(name))) {
      this.click();
    }
    holding.landedOn = new Set(landed.names);
    holding.values = landed.values;
    this.guides = landed.guides;
    this.matrix = this.matrixFor(holding, landed.values);
    return { clipId: holding.start.picture.clipId, before: holding.start.values, after: landed.values };
  }

  /** A finger lifted: `null` while others still hold the picture, and for a tap on the corner handle, which is only dragged. */
  lift(pointerId: number): PlaceResult | null {
    const holding = this.holding;
    if (!holding?.fingers.delete(pointerId)) {
      return null;
    }
    if (holding.fingers.size > 0) {
      this.rebase(holding);
      return null;
    }
    this.holding = null;
    this.guides = [];
    if (!holding.hasMoved) {
      this.matrix = this.left?.picture.matrix ?? null;
      return holding.byHandle ? null : { type: "tapped" };
    }
    return this.leaveAt(holding.start, holding.values);
  }

  /** Leaves the picture of `start` at `after`: what a lift does, and an arrow key. */
  leaveAt(start: PlaceStart, after: PictureValues): Placed {
    const { picture } = start;
    const centre = pictureCentre(picture.matrix, picture.width, picture.height);
    const placed: Placed = { type: "placed", clipId: picture.clipId, before: start.values, after };
    this.matrix = matrixAfterChange(picture.matrix, centre, start.values, after);
    this.left = { placed, picture: { ...picture, matrix: this.matrix } };
    return placed;
  }

  /** The system took a finger: the picture goes back to where the fingers took it. */
  cancel(): void {
    this.holding = null;
    this.guides = [];
    this.matrix = this.left?.picture.matrix ?? null;
  }

  /** The picture is not shown any more: nothing holds it, and no answer is waited for. */
  forget(): void {
    this.left = null;
    this.cancel();
  }

  /**
   * The edit of `placed` was answered and the project's own box is there: the
   * drawn one goes, unless fingers are back or a later edit is on its way.
   */
  settle(placed: Placed): void {
    if (this.left?.placed !== placed) {
      return;
    }
    this.left = null;
    if (this.holding === null) {
      this.matrix = null;
    }
  }

  private rebase(holding: Holding): void {
    holding.base = { values: holding.values, points: [...holding.fingers.values()].slice(0, 2) };
  }

  /** The values the fingers ask for, before any landing. */
  private followedValues(holding: Holding): PictureValues | null {
    const { base, start } = holding;
    const [first, second] = [...holding.fingers.values()];
    const [baseFirst, baseSecond] = base.points;
    if (!first || !baseFirst) {
      return null;
    }
    if (holding.byHandle) {
      return valuesAfterPinch(base.values, [holding.centre, baseFirst], [holding.centre, first], true);
    }
    const { width, height } = start.canvas;
    if (second && baseSecond) {
      const pinched = valuesAfterPinch(base.values, [baseFirst, baseSecond], [first, second], true);
      const now = middleOf(first, second);
      const before = middleOf(baseFirst, baseSecond);
      return valuesAfterMove(pinched, { x: now.x - before.x, y: now.y - before.y }, width, height);
    }
    return valuesAfterMove(base.values, { x: first.x - baseFirst.x, y: first.y - baseFirst.y }, width, height);
  }

  /** `values` put on the places less than `reach` canvas pixels away on each axis, and the names of those places. */
  private landed(
    holding: Holding,
    values: PictureValues,
    reach: Point,
  ): { values: PictureValues; guides: AlignmentGuide[]; names: string[] } {
    const { picture, canvas } = holding.start;
    const isResizing = holding.byHandle || holding.fingers.size > 1;
    const scale = isResizing && Math.abs(values.scale - 1) <= OWN_SCALE_REACH ? 1 : values.scale;
    const isUpright = values.rotation % 90 === 0;
    const names = [...(isUpright ? [`turned ${values.rotation}`] : []), ...(scale === 1 ? ["own size"] : [])];
    const sized = { ...values, scale };
    const alignment = alignmentOf(
      boundsOf(this.matrixFor(holding, sized), picture.width, picture.height),
      canvas,
      this.neighbours,
      reach,
      isUpright && !isResizing ? "all" : "middle",
    );
    if (holding.byHandle) {
      // Its middle stays where it is: nothing to line up.
      return { values: sized, guides: [], names };
    }
    return {
      values: {
        ...sized,
        positionX: sized.positionX + alignment.moved.x,
        positionY: sized.positionY + alignment.moved.y,
      },
      guides: alignment.guides,
      names: [...names, ...guideNames(alignment.guides)],
    };
  }

  private matrixFor(holding: Holding, values: PictureValues): AffineMatrix {
    return matrixAfterChange(holding.start.picture.matrix, holding.centre, holding.start.values, values);
  }
}

/** How far, in canvas pixels, a guide takes the picture on each axis: further where it is on one already. */
function reachOf({ landedOn, start }: Holding): Point {
  const isOn = (direction: AlignmentGuide["direction"]) => [...landedOn].some((name) => name.startsWith(direction));
  const reach = (isHeld: boolean) => (isHeld ? GUIDE_HOLD_IN_CSS_PIXELS : GUIDE_REACH_IN_CSS_PIXELS) / start.screenScale;
  return { x: reach(isOn("upright")), y: reach(isOn("level")) };
}

function middleOf(first: Point, second: Point): Point {
  return { x: (first.x + second.x) / 2, y: (first.y + second.y) / 2 };
}
