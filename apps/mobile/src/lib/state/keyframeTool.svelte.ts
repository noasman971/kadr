// Keyframes on the phone (phase 9r, decision record 0144): a diamond keys what
// it stands for at the playhead, the arrows beside it jump to its keyframes,
// and a sheet changes the curve of the stretch the playhead is in. Beside the
// play button, the diamond keys the selection: the picture of a video, a photo
// or a title (position, size, rotation and opacity together), a sound's volume.
// The Sound sheet has one for the volume. Every change is one undo step
// (`addKeyframes`, `removeKeyframe`, `setKeyframesCurve`).
//
// Values then change as before, by a finger on the preview or a sheet's
// slider: a value with keyframes gets one at the playhead.
//
// The playhead stands on frame starts, and a clip's start does not have to
// (after a speed change, or an edit made on the computer): the keyframe
// "under the playhead" is the closest one less than a frame away, never only
// one at the very same tick, or a second keyframe would land beside it.

import type { ClipValueName, ClipView, EditRequest, KeyframeCurve, ProjectView, PropertyView } from "$desktop/api/types";
import {
  curveName,
  keyframeAt,
  keyframeOffsetsOf,
  nextKeyframeOffset,
  presetCurve,
  previousKeyframeOffset,
  type PresetCurveName,
} from "$desktop/keyframes/keyframes";
import { snapToFrame, ticksPerFrame } from "$desktop/time/ticks";

import { audioClipOf } from "../editing/audioLanes";
import { clipOfView } from "../editing/cutMarks";
import { clipOf, frameRateOf, mainTrackOf } from "../editing/mainTrack";
import { overlayOf } from "../editing/overlayLanes";
import { titleOf } from "../editing/titleLanes";

/** The values a picture's diamond keys together. */
export const PICTURE_VALUES: readonly ClipValueName[] = ["positionX", "positionY", "scale", "rotation", "opacity"];
/** The values a sound's diamond keys. */
export const SOUND_VALUES: readonly ClipValueName[] = ["volume"];
/** The curves the keyframe sheet offers, in its order. */
export const KEYFRAME_CURVES: readonly PresetCurveName[] = ["linear", "easeIn", "easeOut", "easeInOut", "hold"];

/** What the keyframe tool needs of the editor. */
export interface KeyframeToolHost {
  readonly view: ProjectView | null;
  readonly playheadTicks: number;
  readonly selectedClipId: number | null;
  pause(): void;
  seek(ticks: number): void;
  edit(request: EditRequest, openingIdentity: number | null): Promise<number[]>;
}

/** What a diamond stands for: a clip (a title or a sound too) and the values it keys. */
export interface KeyedTarget {
  clip: ClipView;
  values: readonly ClipValueName[];
}

/** Where the playhead is among a target's keyframes; every moment counts from the clip's start. */
export interface KeyframePlace {
  /** Whether the playhead is on the clip: the diamond works only there. */
  isOnClip: boolean;
  /** The keyframe under the playhead. */
  here: number | null;
  previous: number | null;
  next: number | null;
  /** The keyframe starting the stretch the playhead is in, when another one follows: its curve is the one shown. */
  stretchStart: number | null;
}

/** The property of `clip` that `value` names. */
function propertyOf(clip: ClipView, value: ClipValueName): PropertyView {
  return clip[value];
}

/** What the diamond beside the play button keys for clip `clipId`; `null` for a subtitle cue or nothing. */
export function keyedSelectionOf(view: ProjectView, clipId: number | null): KeyedTarget | null {
  if (clipId === null) {
    return null;
  }
  const main = mainTrackOf(view);
  const aboveMain = titleOf(view, clipId)?.title ?? overlayOf(view, clipId)?.clip ?? null;
  const picture = (main ? clipOf(main, clipId) : null) ?? aboveMain;
  if (picture) {
    return { clip: picture, values: PICTURE_VALUES };
  }
  const sound = audioClipOf(view, clipId);
  return sound ? { clip: sound.clip, values: SOUND_VALUES } : null;
}

/** Every moment, from the clip's start, at which one of `values` has a keyframe. */
export function keyframeOffsetsOfValues(clip: ClipView, values: readonly ClipValueName[]): number[] {
  return keyframeOffsetsOf(values.map((value) => propertyOf(clip, value)));
}

/** The values of `values` with a keyframe at `offset`. */
export function valuesKeyedAt(clip: ClipView, values: readonly ClipValueName[], offset: number): ClipValueName[] {
  return values.filter((value) => keyframeAt(propertyOf(clip, value), offset) !== undefined);
}

/** The keyframe of `offsets` closest to `offset`, less than a frame away. */
export function keyframeUnder(offsets: readonly number[], offset: number, frameTicks: number): number | null {
  let closest: number | null = null;
  for (const candidate of offsets) {
    const distance = Math.abs(candidate - offset);
    // A whole frame away, give or take the rounding of frame starts, is the next frame's.
    if (distance < frameTicks - 1 && (closest === null || distance < Math.abs(closest - offset))) {
      closest = candidate;
    }
  }
  return closest;
}

/** Where the playhead at `playheadTicks` is among the keyframes of `target`. */
export function keyframePlaceOf(target: KeyedTarget, playheadTicks: number, frameTicks: number): KeyframePlace {
  const { clip, values } = target;
  const offset = Math.round(playheadTicks) - clip.startTicks;
  const isOnClip = offset >= 0 && offset < clip.durationTicks;
  const offsets = keyframeOffsetsOfValues(clip, values);
  const here = isOnClip ? keyframeUnder(offsets, offset, frameTicks) : null;
  const from = here ?? offset;
  const next = nextKeyframeOffset(offsets, from) ?? null;
  const previous = previousKeyframeOffset(offsets, from) ?? null;
  return { isOnClip, here, previous, next, stretchStart: isOnClip && next !== null ? (here ?? previous) : null };
}

/**
 * The curve that leaves the keyframes at `offset`: a preset's name when they
 * all share it, `null` when they differ or one is a hand-drawn curve.
 */
export function sharedCurveAt(clip: ClipView, values: readonly ClipValueName[], offset: number): PresetCurveName | null {
  const names = new Set(
    values
      .map((value) => keyframeAt(propertyOf(clip, value), offset)?.curve)
      .filter((curve): curve is KeyframeCurve => curve !== undefined)
      .map((curve) => curveName(curve)),
  );
  const [only] = [...names];
  return names.size === 1 && only !== "bezier" && only !== undefined ? only : null;
}

/**
 * `request`, made at the playhead, moved onto the keyframe under it: a value
 * changed there changes that keyframe instead of adding one a fraction of a
 * frame away. Any other request comes back as it is.
 */
export function movedOntoKeyframe(request: EditRequest, view: ProjectView | null): EditRequest {
  if (!view || (request.type !== "setClipValue" && request.type !== "setClipValues") || request.timeTicks == null) {
    return request;
  }
  const clip = clipOfView(view, request.clipId);
  if (!clip) {
    return request;
  }
  const values = request.type === "setClipValue" ? [request.value] : request.changes.map((change) => change.value);
  const { here } = keyframePlaceOf({ clip, values }, request.timeTicks, ticksPerFrame(frameRateOf(view)));
  return here === null ? request : { ...request, timeTicks: clip.startTicks + here };
}

export class KeyframeTool {
  /** The stretch the curve sheet is open on. */
  curveSheet = $state<{
    clipId: number;
    values: readonly ClipValueName[];
    offsetTicks: number;
    openingIdentity: number;
  } | null>(null);

  constructor(private readonly host: KeyframeToolHost) {}

  /** What the diamond beside the play button keys now: the selection, when it can be keyed. */
  get selection(): KeyedTarget | null {
    const view = this.host.view;
    return view ? keyedSelectionOf(view, this.host.selectedClipId) : null;
  }

  /** Where the playhead is among the keyframes of `target`. */
  placeOf(target: KeyedTarget): KeyframePlace {
    const view = this.host.view;
    const frameTicks = view ? ticksPerFrame(frameRateOf(view)) : 0;
    return keyframePlaceOf(target, this.host.playheadTicks, frameTicks);
  }

  /**
   * Keys the values of `target` at the playhead, or removes their keyframes
   * there (one undo step either way). A new keyframe holds the values shown
   * there: nothing moves until one changes elsewhere.
   */
  async toggle(target: KeyedTarget): Promise<void> {
    const view = this.host.view;
    const place = this.placeOf(target);
    if (!view || !place.isOnClip) {
      return;
    }
    this.host.pause();
    const { clip, values } = target;
    const request: EditRequest =
      place.here === null
        ? { type: "addKeyframes", clipId: clip.id, values: [...values], timeTicks: Math.round(this.host.playheadTicks) }
        : {
            type: "removeKeyframe",
            clipId: clip.id,
            values: valuesKeyedAt(clip, values, place.here),
            offsetTicks: place.here,
          };
    await this.host.edit(request, view.openingIdentity);
  }

  /** Moves the playhead to the keyframe of `target` before it. */
  goToPrevious(target: KeyedTarget): void {
    this.goTo(target.clip, this.placeOf(target).previous);
  }

  /** Moves the playhead to the keyframe of `target` after it. */
  goToNext(target: KeyedTarget): void {
    this.goTo(target.clip, this.placeOf(target).next);
  }

  /** Opens the curve sheet on the stretch of `target` the playhead is in. */
  openCurve(target: KeyedTarget): void {
    const view = this.host.view;
    const offsetTicks = this.placeOf(target).stretchStart;
    if (!view || offsetTicks === null) {
      return;
    }
    this.host.pause();
    this.curveSheet = {
      clipId: target.clip.id,
      values: target.values,
      offsetTicks,
      openingIdentity: view.openingIdentity,
    };
  }

  closeCurve(): void {
    this.curveSheet = null;
  }

  /** The keyframes the curve sheet changes, while they exist in the opening it was opened on. */
  get curveTarget(): { clip: ClipView; values: ClipValueName[]; offsetTicks: number } | null {
    const sheet = this.curveSheet;
    const view = this.host.view;
    if (!sheet || !view || view.openingIdentity !== sheet.openingIdentity) {
      return null;
    }
    const clip = clipOfView(view, sheet.clipId);
    const values = clip ? valuesKeyedAt(clip, sheet.values, sheet.offsetTicks) : [];
    return clip && values.length > 0 ? { clip, values, offsetTicks: sheet.offsetTicks } : null;
  }

  /** Gives the curve sheet's stretch the curve `name` (one undo step). */
  async setCurve(name: PresetCurveName): Promise<void> {
    const sheet = this.curveSheet;
    const target = this.curveTarget;
    if (!sheet || !target || sharedCurveAt(target.clip, target.values, target.offsetTicks) === name) {
      return;
    }
    await this.host.edit(
      {
        type: "setKeyframesCurve",
        clipId: target.clip.id,
        values: target.values,
        offsetTicks: target.offsetTicks,
        curve: presetCurve(name),
      },
      sheet.openingIdentity,
    );
  }

  /** Closes the curve sheet when its keyframes are gone (removed, undone, another project). */
  viewChanged(): void {
    if (this.curveSheet && this.curveTarget === null) {
      this.closeCurve();
    }
  }

  /** The project was left. */
  forget(): void {
    this.closeCurve();
  }

  /** Moves the playhead to the frame showing the keyframe at `offset` of `clip`, never one before the clip. */
  private goTo(clip: ClipView, offset: number | null): void {
    const view = this.host.view;
    if (!view || offset === null) {
      return;
    }
    const frameRate = frameRateOf(view);
    const frame = snapToFrame(clip.startTicks + offset, frameRate);
    // `seek` snaps down to the frame a time falls in: half a frame further names the next one safely.
    this.host.seek(frame < clip.startTicks ? frame + Math.ceil(1.5 * ticksPerFrame(frameRate)) : frame);
  }
}
