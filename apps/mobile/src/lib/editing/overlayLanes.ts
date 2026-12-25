// The touch timeline's overlay lanes (decision record 0157): the videos and
// photos laid over the main one. Each video track above the main one that
// holds a picture is a lane, under the title lanes. A tap selects an overlay,
// its handles move its edges within what its file holds, and a finger moves it
// along its lane, between the clips around it. Beyond a few, the lanes share one
// height: each one more would take its place from the preview. The tools
// *Overlay*, *Move on top* and *Move to the video* put clips there and back
// (`kadr_app_backend::editing::overlays`). Pure functions of the project view,
// so they are tested without a back end or a screen.

import type { ClipView, EditRequest, ProjectView, TrackView } from "$desktop/api/types";
import { snapToFrame, type FrameRate } from "$desktop/time/ticks";

import type { MediaPlacement } from "../api/editorBackend";
import { insertionAt } from "./audioLanes";
import { clipOf, frameRateOf, mainTrackOf, type ClipEdge } from "./mainTrack";
import { isOverlayTrack, titleTimesAfterTrim, tracksAboveMainOf, type ClipTimes } from "./titleLanes";

/** The height the timeline grows by for each of the first overlay lanes, in CSS pixels, the space under it included. */
export const TALLEST_LANE_STEP = 40;
/** How many lanes are that high: more of them share the same place. */
const TALL_LANE_COUNT = 3;
/** The least a lane keeps however many there are: a finger still tells it from the next one. */
const THINNEST_LANE_STEP = 12;
/** The space under each lane, smaller under the thin ones. */
const LANE_GAP = 4;
const THIN_LANE_GAP = 2;
const THIN_LANE_STEP = 20;
/** The space between what is above and the first lane, as for the other lanes. */
const FIRST_LANE_MARGIN = 8;

/** An overlay and the track it is on. */
export interface OverlayOnTrack {
  track: TrackView;
  clip: ClipView;
}

/** The tracks drawn as overlay lanes, the top one first. */
export function overlayTracksOf(view: ProjectView): TrackView[] {
  return tracksAboveMainOf(view).filter(isOverlayTrack);
}

/** Overlay `clipId` with its track; `null` for anything else, a title on an overlay lane included. */
export function overlayOf(view: ProjectView, clipId: number): OverlayOnTrack | null {
  for (const track of overlayTracksOf(view)) {
    const clip = clipOf(track, clipId);
    if (clip && clip.kind !== "text") {
      return { track, clip };
    }
  }
  return null;
}

/** The height of each of `laneCount` lanes with the space under it, in CSS pixels. */
function laneStepOf(laneCount: number): number {
  const shared = Math.floor((TALL_LANE_COUNT * TALLEST_LANE_STEP) / Math.max(1, laneCount));
  return Math.min(TALLEST_LANE_STEP, Math.max(THINNEST_LANE_STEP, shared));
}

function laneGapOf(laneCount: number): number {
  return laneStepOf(laneCount) < THIN_LANE_STEP ? THIN_LANE_GAP : LANE_GAP;
}

/** The height the timeline grows by for `laneCount` overlay lanes, in CSS pixels. */
export function overlayLanesHeightOf(laneCount: number): number {
  return laneCount * laneStepOf(laneCount);
}

/** The overlay lanes' places, in CSS pixels from the timeline's top, under what is `top` high (the ruler and the title lanes). */
export function overlayLanesOf(laneCount: number, top: number): Array<{ top: number; height: number }> {
  const step = laneStepOf(laneCount);
  return Array.from({ length: laneCount }, (_, index) => ({
    top: top + FIRST_LANE_MARGIN + index * step,
    height: step - laneGapOf(laneCount),
  }));
}

/** The index of the overlay lane under a finger at `y` (with half the gap around each lane), `null` when none. */
export function overlayLaneUnderFinger(y: number, lanes: Array<{ top: number; height: number }>): number | null {
  const reach = laneGapOf(lanes.length) / 2;
  const index = lanes.findIndex((lane) => y >= lane.top - reach && y < lane.top + lane.height + reach);
  return index >= 0 ? index : null;
}

/** Whether the main track has a video or a photo: something an overlay can go over. */
export function hasMainPicture(view: ProjectView): boolean {
  return mainTrackOf(view)?.clips.some((clip) => clip.kind !== "text") ?? false;
}

/** Where *Overlay* puts the files chosen: over the main video, from the frame the playhead shows. */
export function overlayPlacementAt(view: ProjectView, playheadTicks: number): MediaPlacement {
  return { kind: "overlay", startTicks: snapToFrame(Math.max(0, playheadTicks), frameRateOf(view)) };
}

/**
 * Where a clip of an overlay lane would start and end once its `edge` moved by
 * `movedTicks`: as a title's, and never past either end of its file. A title on
 * the lane has no file and moves freely.
 */
export function overlayTimesAfterTrim(
  track: TrackView,
  clip: ClipView,
  edge: ClipEdge,
  movedTicks: number,
  frameRate: FrameRate,
  isExact = false,
): ClipTimes {
  const times = titleTimesAfterTrim(track, clip, edge, movedTicks, frameRate, isExact);
  // An edge as far as the file goes may be between two frames.
  if (edge === "start") {
    return { ...times, startTicks: Math.max(times.startTicks, clip.startTicks - ticksLeftInFile(clip, "start")) };
  }
  const latest = clip.startTicks + clip.durationTicks + ticksLeftInFile(clip, "end");
  return { ...times, endTicks: Math.min(times.endTicks, latest) };
}

/**
 * How much of its file `clip` does not show beyond `edge`, in timeline ticks at
 * its speed: `Infinity` where nothing limits it. Along a speed curve the back
 * end alone can tell: such a clip only gets shorter here.
 */
function ticksLeftInFile(clip: ClipView, edge: ClipEdge): number {
  if (clip.kind === "text" || clip.kind === "freezeFrame") {
    return Number.POSITIVE_INFINITY;
  }
  if (clip.speedCurve !== null || clip.speed <= 0) {
    return 0;
  }
  const isFileStart = (edge === "start") === (clip.direction === "forward");
  const beforeRange = clip.sourceStartTicks ?? 0;
  // A photo lasts as long as it is asked to.
  const fileEnd = clip.sourceDurationTicks ?? Number.POSITIVE_INFINITY;
  const ticks = isFileStart ? beforeRange : fileEnd - (clip.sourceEndTicks ?? 0);
  return Math.max(0, Math.floor(ticks / clip.speed));
}

/** The request that lays main-track clip `clipId` over the others; `null` when it is alone there, or elsewhere. */
export function moveOnTopRequestOf(view: ProjectView, clipId: number): EditRequest | null {
  const main = mainTrackOf(view);
  const clip = main && clipOf(main, clipId);
  if (!main || !clip || clip.kind === "text" || main.clips.length < 2) {
    return null;
  }
  return { type: "moveClipToOverlay", clipId };
}

/** The request that puts overlay `clipId` into the main video, at the cut nearest the playhead; `null` when it is no overlay. */
export function moveToVideoRequestOf(view: ProjectView, clipId: number, playheadTicks: number): EditRequest | null {
  const placement = insertionAt(view, playheadTicks);
  if (!overlayOf(view, clipId) || placement.kind !== "insertedBefore") {
    return null;
  }
  return { type: "moveOverlayToMain", clipId, beforeClipId: placement.clipId };
}

/** One copy of overlay `clipId`: after it, or with it where the main video ends. */
export function duplicateOverlayRequestOf(clipId: number): EditRequest {
  return { type: "duplicateOverlay", clipId };
}

/** The request that deletes overlay `clipId`, and its lane when it was alone there. */
export function removeOverlayRequestOf(clipId: number): EditRequest {
  return { type: "removeOverlay", clipId };
}
