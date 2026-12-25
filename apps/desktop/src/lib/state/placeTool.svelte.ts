// Placing a title or a clip with the mouse on the preview (docs/ux.md, "Place it
// on the picture"; decision record 0159): what is chosen and where it is under the
// playhead, a press that moves, resizes or turns it, and the arrow keys. While the
// mouse moves, the preview is asked for the project as the edit would leave it
// (`trial`) and nothing is sent; letting go sends one `setClipValues`, a keyframe at
// the playhead for the values that are animated.
//
// A press keeps the clip and the project it started on. An undo, Claude's edit or
// another project arriving meanwhile ends it, and nothing is sent.

import { backend } from "../api/backend";
import type { ClipView, EditRequest, ProjectView } from "../api/types";
import type { AffineMatrix, Point } from "../blur/sourceMapping";
import type { AlignmentGuide } from "../preview/alignmentGuides";
import { elementsShownAt, placeOf, type PlacedPicture } from "../preview/canvasElements";
import {
  elementHeldAt,
  movedBounds,
  movedPlacement,
  reachesAcross,
  resizedPlacement,
  topElementAt,
  turnAround,
  turnedPlacement,
  type Placement,
  type PlacingKeys,
  type PlacingStart,
} from "../preview/mousePlacing";
import { changedValues, matrixAfterChange, pictureCentre, pictureValuesAt, type PictureValues } from "../preview/pictureGestures";
import { findClip } from "../timeline/clipIndex";
import { snapToFrame } from "../time/ticks";
import { blurTool } from "./blurTool.svelte";
import { editor } from "./editor.svelte";
import { fullScreenPreview } from "./fullScreenPreview.svelte";
import { keyColorPicker } from "./keyColorPicker.svelte";
import { playback } from "./playback.svelte";

/** What a press does: on the element, on one of its corners, on its round handle. */
export type PressKind = "move" | "resize" | "turn";

/** A mouse that moved less than this (pixels of the screen) clicked. */
const CLICK_DISTANCE_ON_SCREEN = 4;
/** What the mouse is this close to (pixels of the screen) is under it: titles can be thin. */
const REACH_ON_SCREEN = 4;
/** The arrow keys pressed closer together than this make one undo step. */
const NUDGE_PAUSE_IN_MILLISECONDS = 500;

/** The moment of a project a gesture is about. */
interface Moment {
  openingIdentity: number;
  revision: number;
  ticks: number;
}

/** A gesture on one clip: what it starts from, and when. */
interface Gesture extends PlacingStart {
  moment: Moment;
}

/** The mouse's button is down. */
interface Press {
  kind: PressKind;
  from: Point;
  latest: Point;
  keys: PlacingKeys;
  screenScale: number;
  hasMoved: boolean;
  /** How far it turned so far. */
  turned: number;
  /** The top element under the point pressed: what a click selects. */
  clicked: PlacedPicture | null;
  /** The moment of the project it is about, once the edits asked before it are answered. */
  moment: Moment | null;
  gesture: Gesture | null;
  ready: Promise<void>;
}

/** An element drawn away from where the project has it: under the mouse, or until its edit is answered. */
interface Placed {
  gesture: Gesture;
  values: PictureValues;
  matrix: AffineMatrix;
}

/** Arrow keys pressed one after the other. */
interface NudgeSeries {
  gesture: Gesture;
  /** Where the project had the clip: elsewhere than the series starts from while the edit before it is not answered. */
  inProject: PictureValues;
  moved: Point;
  timer: ReturnType<typeof setTimeout>;
}

class PlaceTool {
  /** The edit being tried out, which the preview draws (`null`: the project as it is). */
  trial = $state.raw<EditRequest | null>(null);
  /** The guides what is moved is on. */
  guides = $state.raw<AlignmentGuide[]>([]);
  /** What the press is changing, and the values it is at, once the mouse moved. */
  readout = $state.raw<{ kind: PressKind; values: PictureValues } | null>(null);

  /** Where the project has the chosen clip. */
  private picture = $state.raw<PlacedPicture | null>(null);
  private placed = $state.raw<Placed | null>(null);
  private held: Press | null = null;
  private nudges: NudgeSeries | null = null;
  private lastAsked: Promise<void> = Promise.resolve();
  private askNumber = 0;

  /** The moment the preview shows: past the end, the last frame's. */
  readonly shownTicks = $derived.by(() => {
    const duration = editor.view?.durationTicks ?? 0;
    return editor.playheadTicks < duration
      ? editor.playheadTicks
      : snapToFrame(Math.max(0, duration - 1), editor.frameRate);
  });

  /** Whether the mouse places things on the preview now. */
  readonly isOn = $derived(
    (editor.view?.durationTicks ?? 0) > 0 &&
      !playback.isPlaying &&
      !playback.isStarting &&
      blurTool.phase === "off" &&
      !keyColorPicker.isActive &&
      !fullScreenPreview.isOn,
  );

  /** The clip chosen, when it is alone and its picture shows under the playhead. */
  readonly clip = $derived.by(() => {
    const view = editor.view;
    const clipId = editor.selectedClipIds[0];
    if (!view || clipId === undefined || editor.selectedClipIds.length > 1) {
      return null;
    }
    const clip = findClip(view, clipId);
    return clip && isPlaceable(view, clip, this.shownTicks) ? clip : null;
  });

  /** The chosen element where it is drawn now, and its turn; `null` when there is nothing to hold. */
  readonly box = $derived.by((): (PlacedPicture & { rotation: number }) | null => {
    const clip = this.isOn ? this.clip : null;
    if (!clip) {
      return null;
    }
    const placed = this.placed;
    if (placed && placed.gesture.picture.clipId === clip.id) {
      const { picture, values } = placed.gesture;
      // A size or a turn not answered yet is left out: only what stays in sight is read there.
      const moved = { x: placed.values.positionX - values.positionX, y: placed.values.positionY - values.positionY };
      return {
        ...picture,
        matrix: placed.matrix,
        resting: movedBounds(picture.resting, moved),
        rotation: placed.values.rotation,
      };
    }
    const picture = this.picture;
    return picture?.clipId === clip.id
      ? { ...picture, rotation: pictureValuesAt(clip, this.shownTicks).rotation }
      : null;
  });

  constructor() {
    editor.onViewChanged((view) => {
      const moment = this.held?.moment;
      if (moment && (moment.revision !== view.revision || moment.openingIdentity !== view.openingIdentity)) {
        this.cancel();
      }
      this.dropOvertakenNudges();
    });
    editor.onProjectLeft(() => this.forget());
  }

  /** Whether the mouse holds something. */
  get isHeld(): boolean {
    return this.held !== null;
  }

  /** Asks again where the chosen clip is: the playhead, the project or the choice changed. */
  refresh(): Promise<void> {
    this.lastAsked = this.askWhereItIs();
    return this.lastAsked;
  }

  /** Lets go when what the mouse holds is no longer chosen, or no longer shown. */
  checkHeld(): void {
    const gesture = this.held?.gesture;
    if (gesture && (!this.isOn || this.clip?.id !== gesture.picture.clipId || this.shownTicks !== gesture.moment.ticks)) {
      this.cancel();
    }
    const nudged = this.nudges?.gesture;
    if (nudged && (this.clip?.id !== nudged.picture.clipId || this.shownTicks !== nudged.moment.ticks)) {
      this.finishNudges();
    }
  }

  /**
   * The button went down at canvas point `point`, on what is chosen, on something
   * else (which gets chosen), or beside everything. The video behind everything is
   * only chosen: moving it takes another press. `screenScale` is the preview's pixels
   * per canvas pixel.
   */
  press(kind: PressKind, point: Point, keys: PlacingKeys, screenScale: number): void {
    this.finishNudges();
    this.cancel();
    const press: Press = {
      kind,
      from: point,
      latest: point,
      keys,
      screenScale,
      hasMoved: false,
      turned: 0,
      clicked: null,
      moment: null,
      gesture: null,
      ready: Promise.resolve(),
    };
    this.held = press;
    press.ready = this.takeHold(press);
  }

  /** The mouse went to `point`, or a key was pressed or let go there. */
  move(point: Point, keys: PlacingKeys): void {
    const press = this.held;
    if (!press) {
      return;
    }
    if (press.gesture && press.kind === "turn") {
      press.turned += turnAround(press.gesture, press.latest, point);
    }
    press.latest = point;
    press.keys = keys;
    const travelled = Math.hypot(point.x - press.from.x, point.y - press.from.y) * press.screenScale;
    press.hasMoved = press.hasMoved || travelled >= CLICK_DISTANCE_ON_SCREEN;
    this.follow(press);
  }

  /** A key was pressed or let go without moving the mouse. */
  changeKeys(keys: PlacingKeys): void {
    if (this.held) {
      this.move(this.held.latest, keys);
    }
  }

  /** The button came up: the element stays there (one undo step), or a click chose what is under it. */
  async release(): Promise<void> {
    const press = this.held;
    if (!press) {
      return;
    }
    await press.ready;
    if (this.held !== press) {
      return;
    }
    const hasPlaced = this.readout !== null;
    this.held = null;
    this.guides = [];
    this.readout = null;
    if (hasPlaced) {
      await this.sendPlaced();
    } else if (!press.hasMoved && press.kind === "move" && press.moment) {
      this.choose(press.clicked?.clipId ?? null);
    }
  }

  /** The press ends and everything goes back where it was (Escape, the pointer lost). */
  cancel(): void {
    const press = this.held;
    this.held = null;
    this.guides = [];
    if (press && this.readout) {
      // Only what this press drew: an edit sent before may still be on its way.
      this.placed = null;
      this.trial = null;
    }
    this.readout = null;
  }

  /** An arrow key moves what is chosen by `by` canvas pixels. Returns whether there was something to move. */
  nudge(by: Point, screenScale: number): boolean {
    const view = editor.view;
    const clip = this.clip;
    const box = this.box;
    if (!view || !clip || !box || this.held) {
      return false;
    }
    const series = this.nudges ?? {
      gesture: this.gestureFrom(view, box, this.valuesOf(clip), screenScale),
      inProject: pictureValuesAt(clip, this.shownTicks),
      moved: { x: 0, y: 0 },
      timer: undefined,
    };
    clearTimeout(series.timer);
    const moved = { x: series.moved.x + by.x, y: series.moved.y + by.y };
    const timer = setTimeout(() => this.finishNudges(), NUDGE_PAUSE_IN_MILLISECONDS);
    this.nudges = { ...series, moved, timer };
    this.show(series.gesture, movedPlacement(series.gesture, moved, { isFree: true, isSteady: false }));
    return true;
  }

  /** Sends what the arrow keys did so far, as one undo step. */
  finishNudges(): void {
    const series = this.nudges;
    if (series) {
      clearTimeout(series.timer);
      this.nudges = null;
      void this.sendPlaced();
    }
  }

  /** A press on the grey around the picture is one beside everything: the choice goes. */
  letGoOfChoice(): void {
    if (this.isOn) {
      this.finishNudges();
      this.choose(null);
    }
  }

  /** A double click at `point`: the words of the title there are ready to be typed over. */
  async editWordsAt(point: Point, screenScale: number): Promise<void> {
    await editor.changesAskedSoFar();
    const view = editor.view;
    if (!view || !this.isOn) {
      return;
    }
    const elements = await elementsShownAt(view, this.shownTicks, backend);
    const top = topElementAt(elements, point, REACH_ON_SCREEN / screenScale);
    if (top && editor.clipOfOpening(view.openingIdentity, top.clipId)?.kind === "text") {
      this.choose(top.clipId);
      editor.clipToFocusForText = top.clipId;
    }
  }

  /**
   * Another hand (Claude's) moved the clip the arrow keys are moving: sending what
   * they did so far would undo it, so it is forgotten. A change of something else
   * leaves them alone, and so does the answer to the edit they went on from.
   */
  private dropOvertakenNudges(): void {
    const series = this.nudges;
    if (!series) {
      return;
    }
    const { moment, picture, values } = series.gesture;
    const clip = editor.clipOfOpening(moment.openingIdentity, picture.clipId);
    const now = clip && pictureValuesAt(clip, moment.ticks);
    if (now && (isSamePlace(now, series.inProject) || isSamePlace(now, values))) {
      return;
    }
    clearTimeout(series.timer);
    this.nudges = null;
    this.placed = null;
    this.trial = null;
  }

  /** The project was left: nothing of it is held nor sent. */
  private forget(): void {
    clearTimeout(this.nudges?.timer);
    this.nudges = null;
    this.cancel();
    this.placed = null;
    this.trial = null;
    this.picture = null;
    this.askNumber += 1;
  }

  private choose(clipId: number | null): void {
    const chosen = clipId === null ? [] : [clipId];
    if (chosen.length !== editor.selectedClipIds.length || chosen[0] !== editor.selectedClipIds[0]) {
      editor.selectedClipIds = chosen;
    }
  }

  private async askWhereItIs(): Promise<void> {
    this.askNumber += 1;
    const number = this.askNumber;
    const clip = this.isOn ? this.clip : null;
    if (this.picture && this.picture.clipId !== clip?.id) {
      this.picture = null;
    }
    const picture = clip && (await placeOf(clip, this.shownTicks, backend));
    if (number === this.askNumber) {
      this.picture = picture;
    }
  }

  /**
   * Finds what is under the button that went down. A field of the inspector that
   * loses the focus sends its value first: the press starts from the project as
   * those edits leave it.
   */
  private async takeHold(press: Press): Promise<void> {
    await editor.changesAskedSoFar();
    const view = editor.view;
    if (this.held !== press || !view) {
      return;
    }
    const ticks = this.shownTicks;
    press.moment = { openingIdentity: view.openingIdentity, revision: view.revision, ticks };
    const elements = await elementsShownAt(view, ticks, backend);
    if (this.held !== press) {
      return;
    }
    const reach = REACH_ON_SCREEN / press.screenScale;
    const chosenId = this.clip?.id ?? null;
    press.clicked = topElementAt(elements, press.from, reach);
    const element =
      press.kind === "move"
        ? elementHeldAt(elements, chosenId, press.from, reach)
        : elements.find((candidate) => candidate.clipId === chosenId);
    const clip = element && findClip(view, element.clipId);
    // The playhead may have moved while the back end answered.
    if (!element || !clip || this.shownTicks !== ticks) {
      return;
    }
    this.choose(clip.id);
    const gesture = this.gestureFrom(view, element, pictureValuesAt(clip, ticks), press.screenScale);
    if (clip.id !== chosenId && clip.kind !== "text" && reachesAcross(element.resting, gesture.canvas)) {
      return;
    }
    press.gesture = {
      ...gesture,
      neighbours: elements.filter((other) => other !== element).map((other) => other.resting),
    };
    if (press.kind === "turn") {
      press.turned = turnAround(press.gesture, press.from, press.latest);
    }
    this.follow(press);
  }

  /** `clip`'s values as it is drawn now: the edit that left it there may not be answered yet. */
  private valuesOf(clip: ClipView): PictureValues {
    const placed = this.placed;
    return placed?.gesture.picture.clipId === clip.id ? placed.values : pictureValuesAt(clip, this.shownTicks);
  }

  /** A gesture at the moment shown, on `picture` drawn with `values`. */
  private gestureFrom(view: ProjectView, picture: PlacedPicture, values: PictureValues, screenScale: number): Gesture {
    const { clipId, matrix, width, height, resting } = picture;
    return {
      moment: { openingIdentity: view.openingIdentity, revision: view.revision, ticks: this.shownTicks },
      picture: { clipId, matrix, width, height, resting },
      values,
      canvas: { width: view.settings.canvasWidth, height: view.settings.canvasHeight },
      neighbours: [],
      screenScale,
    };
  }

  /** The element goes where the mouse takes it. */
  private follow(press: Press): void {
    const gesture = press.gesture;
    if (!gesture || !press.hasMoved) {
      return;
    }
    const placement = placementOf(press, gesture);
    this.show(gesture, placement);
    this.guides = placement.guides;
    this.readout = { kind: press.kind, values: placement.values };
  }

  private show(gesture: Gesture, { values }: Placement): void {
    const { picture } = gesture;
    const centre = pictureCentre(picture.matrix, picture.width, picture.height);
    this.placed = { gesture, values, matrix: matrixAfterChange(picture.matrix, centre, gesture.values, values) };
    this.trial = requestOf(this.placed);
  }

  /** Sends where the element was left; it stays drawn there until the project says so itself. */
  private async sendPlaced(): Promise<void> {
    const placed = this.placed;
    const request = placed && requestOf(placed);
    if (placed && request) {
      const { openingIdentity } = placed.gesture.moment;
      if (editor.clipOfOpening(openingIdentity, placed.gesture.picture.clipId)) {
        await editor.edit(request, openingIdentity);
      }
      if (this.placed !== placed) {
        return;
      }
      this.trial = null;
      await this.asked();
    }
    if (this.placed === placed) {
      this.placed = null;
      this.trial = null;
    }
  }

  /** Resolves once the project's own place is known, the last asked. */
  private async asked(): Promise<void> {
    void this.refresh();
    let last: Promise<void>;
    do {
      last = this.lastAsked;
      await last;
    } while (last !== this.lastAsked);
  }
}

/** Whether `clip` has a picture to hold on the preview at `ticks`. */
function isPlaceable(view: ProjectView, clip: ClipView, ticks: number): boolean {
  const track = view.tracks.find((candidate) => candidate.id === clip.trackId);
  return (
    track?.kind === "video" &&
    !track.isHidden &&
    clip.kind !== "subtitle" &&
    (clip.kind === "text" || clip.hasPicture) &&
    clip.startTicks <= ticks &&
    ticks < clip.startTicks + clip.durationTicks
  );
}

/** Whether a clip at `now` is where `values` put it, but for the rounding of the values sent. */
function isSamePlace(now: PictureValues, values: PictureValues): boolean {
  const roundedAway = 1e-3;
  return changedValues(now, values).every(
    ({ value, amount }) => Math.abs(amount - now[value as keyof PictureValues]) <= roundedAway,
  );
}

function placementOf(press: Press, gesture: Gesture): Placement {
  const { from, latest, keys } = press;
  switch (press.kind) {
    case "move":
      return movedPlacement(gesture, { x: latest.x - from.x, y: latest.y - from.y }, keys);
    case "resize":
      return resizedPlacement(gesture, from, latest, keys);
    case "turn":
      return turnedPlacement(gesture, press.turned, keys);
  }
}

/** The one edit that leaves the element there; `null` when that is where it was. */
function requestOf({ gesture, values }: Placed): EditRequest | null {
  const changes = changedValues(gesture.values, values);
  return changes.length === 0
    ? null
    : { type: "setClipValues", clipId: gesture.picture.clipId, changes, timeTicks: gesture.moment.ticks };
}

export const placeTool = new PlaceTool();
