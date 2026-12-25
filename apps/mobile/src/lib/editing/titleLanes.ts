// The touch timeline's title lanes (phase 9l, decision record 0150): titles
// go on *Titles* tracks above the videos (`editing/titles.rs`), and each video
// track other than the main one is a lane at the top of the timeline, unless
// it holds a video or a photo (`overlayLanes.ts`). A tap selects a title; the
// selected title's handles move its edges and a finger moves it along its lane,
// between the titles around it. Pure functions of the project view, so they are
// tested without a back end or a screen.

import type { ClipView, EditRequest, ProjectView, TitleStyle, TrackView } from "$desktop/api/types";
import { snapToFrame, ticksPerFrame, type FrameRate } from "$desktop/time/ticks";

import { clipAt, mainTrackOf, type ClipEdge } from "./mainTrack";

/** A title lane's height, in CSS pixels. */
export const TITLE_LANE_HEIGHT = 30;
/** The space under each title lane, in CSS pixels. */
export const TITLE_LANE_GAP = 4;
/** The height the timeline grows by for each title lane. */
export const TITLE_LANE_STEP = TITLE_LANE_HEIGHT + TITLE_LANE_GAP;
/** The space between the ruler and the first lane, as for subtitle lanes. */
const FIRST_LANE_MARGIN = 8;

/** A title and the track it is on. */
export interface TitleOnTrack {
  track: TrackView;
  title: ClipView;
}

/** Where a clip would start and end. */
export interface ClipTimes {
  startTicks: number;
  endTicks: number;
}

/** Every video track above the main one, the top one first: the title lanes and the overlay lanes. */
export function tracksAboveMainOf(view: ProjectView): TrackView[] {
  const main = mainTrackOf(view);
  return view.tracks.filter((track) => track.kind === "video" && track.id !== main?.id);
}

/**
 * Whether a track above the main one is an overlay lane: a video, a photo or a
 * freeze frame is on it. The computer can put titles beside them on the track.
 */
export function isOverlayTrack(track: TrackView): boolean {
  return track.clips.some((clip) => clip.kind !== "text");
}

/** The tracks drawn as title lanes, the top one first: those above the main one that hold no picture. */
export function titleTracksOf(view: ProjectView): TrackView[] {
  return tracksAboveMainOf(view).filter((track) => !isOverlayTrack(track));
}

/** Title `clipId` with its track, a title lane or an overlay lane; `null` when neither holds a title of that id. */
export function titleOf(view: ProjectView, clipId: number): TitleOnTrack | null {
  for (const track of tracksAboveMainOf(view)) {
    const title = track.clips.find((clip) => clip.id === clipId);
    if (title && title.kind === "text") {
      return { track, title };
    }
  }
  return null;
}

/** The clip of a title lane showing at `ticks`, whatever it is (a clip's end belongs to the next one). */
export function laneClipAt(track: TrackView, ticks: number): ClipView | null {
  return clipAt(track, ticks);
}

/** The title lanes' places, in CSS pixels from the timeline's top, under a ruler of `rulerHeight`. */
export function titleLanesOf(laneCount: number, rulerHeight: number): Array<{ top: number; height: number }> {
  return Array.from({ length: laneCount }, (_, index) => ({
    top: rulerHeight + FIRST_LANE_MARGIN + index * TITLE_LANE_STEP,
    height: TITLE_LANE_HEIGHT,
  }));
}

/** The index of the title lane under a finger at `y` (with half the gap around each lane), `null` when none. */
export function titleLaneUnderFinger(y: number, lanes: Array<{ top: number; height: number }>): number | null {
  const reach = TITLE_LANE_GAP / 2;
  const index = lanes.findIndex((lane) => y >= lane.top - reach && y < lane.top + lane.height + reach);
  return index >= 0 ? index : null;
}

/** The request adding a title of `words` at the frame the playhead shows; `null` for empty words. */
export function addTitleRequestAt(
  playheadTicks: number,
  frameRate: FrameRate,
  words: string,
  style: TitleStyle,
): EditRequest | null {
  if (words.trim() === "") {
    return null;
  }
  return { type: "addTitle", startTicks: snapToFrame(Math.max(0, playheadTicks), frameRate), text: words, style };
}

/** The request giving `title` the words `text`; `null` when they are the same or empty. */
export function titleWordsRequestOf(title: ClipView, text: string): EditRequest | null {
  if (text.trim() === "" || text === (title.text?.text ?? "")) {
    return null;
  }
  return { type: "setClipText", clipId: title.id, changes: { text } };
}

/**
 * Where `title` would start and end once its `edge` moved by `movedTicks`
 * along the timeline (rightwards positive): on a frame's start, at least one
 * frame long, never over the clip before or after it on `track` (a track
 * holds one clip at a time), never before the timeline's start. `isExact` keeps
 * the moment itself: another clip's edge, which may be between two frames.
 */
export function titleTimesAfterTrim(
  track: TrackView,
  title: ClipView,
  edge: ClipEdge,
  movedTicks: number,
  frameRate: FrameRate,
  isExact = false,
): ClipTimes {
  const oneFrame = ticksPerFrame(frameRate);
  const startTicks = title.startTicks;
  const endTicks = title.startTicks + title.durationTicks;
  if (!isExact && Math.abs(movedTicks) < oneFrame / 2) {
    return { startTicks, endTicks };
  }
  const { previousEnd, nextStart } = neighboursOf(track, title);
  if (edge === "start") {
    const wanted = isExact ? startTicks + movedTicks : nearestFrameStart(startTicks + movedTicks, frameRate);
    const latest = Math.max(previousEnd, endTicks - oneFrame);
    return { startTicks: Math.min(Math.max(wanted, previousEnd), latest), endTicks };
  }
  const wanted = isExact ? endTicks + movedTicks : nearestFrameStart(endTicks + movedTicks, frameRate);
  const latest = nextStart ?? Number.POSITIVE_INFINITY;
  const earliest = Math.min(startTicks + oneFrame, latest);
  return { startTicks, endTicks: Math.max(Math.min(wanted, latest), earliest) };
}

/**
 * Where `title` would start once moved by `movedTicks` along its lane: on a
 * frame's start, never before the timeline's start, and only into the free
 * space between the clips around it (it stops against them). `isExact` keeps
 * the moment itself, as for a trim.
 */
export function titleStartAfterMove(
  track: TrackView,
  title: ClipView,
  movedTicks: number,
  frameRate: FrameRate,
  isExact = false,
): number {
  const oneFrame = ticksPerFrame(frameRate);
  if (!isExact && Math.abs(movedTicks) < oneFrame / 2) {
    return title.startTicks;
  }
  const { previousEnd, nextStart } = neighboursOf(track, title);
  const wanted = isExact ? title.startTicks + movedTicks : nearestFrameStart(title.startTicks + movedTicks, frameRate);
  const latest = nextStart === null ? Number.POSITIVE_INFINITY : nextStart - title.durationTicks;
  return Math.max(previousEnd, Math.min(wanted, Math.max(latest, previousEnd)));
}

/** The request giving `title` the times `times`, one edge at a time; `null` when neither moved. */
export function titleTrimRequestOf(title: ClipView, times: ClipTimes): EditRequest | null {
  if (times.startTicks !== title.startTicks) {
    return { type: "trimClip", clipId: title.id, edge: "start", timeTicks: times.startTicks };
  }
  if (times.endTicks !== title.startTicks + title.durationTicks) {
    return { type: "trimClip", clipId: title.id, edge: "end", timeTicks: times.endTicks };
  }
  return null;
}

/** The request moving `title` to `startTicks` on its own lane; `null` when it stays. */
export function titleMoveRequestOf(title: ClipView, startTicks: number): EditRequest | null {
  if (startTicks === title.startTicks) {
    return null;
  }
  return { type: "moveClip", clipId: title.id, trackId: title.trackId, startTicks };
}

/** The request cutting `title` in two at the frame the playhead shows; `null` when the playhead is not inside it. */
export function splitTitleRequestAt(title: ClipView, playheadTicks: number, frameRate: FrameRate): EditRequest | null {
  const time = snapToFrame(playheadTicks, frameRate);
  if (time <= title.startTicks || time >= title.startTicks + title.durationTicks) {
    return null;
  }
  return { type: "splitClips", clipIds: [title.id], timeTicks: time };
}

/**
 * Where the playhead goes to show `title` once selected, when it is not on it:
 * after its entry animation (where it shows whole), and inside it.
 */
export function momentShowingTitle(title: ClipView, playheadTicks: number, frameRate: FrameRate): number | null {
  const endTicks = title.startTicks + title.durationTicks;
  if (playheadTicks >= title.startTicks && playheadTicks < endTicks) {
    return null;
  }
  const oneFrame = ticksPerFrame(frameRate);
  const entry = title.textAnimations?.entry?.durationTicks ?? 0;
  const lastFrame = Math.max(title.startTicks, snapToFrame(endTicks - 1, frameRate));
  return Math.min(snapToFrame(title.startTicks + entry + oneFrame - 1, frameRate), lastFrame);
}

/** The frame start nearest to `ticks`, never before the timeline's start. */
function nearestFrameStart(ticks: number, frameRate: FrameRate): number {
  return snapToFrame(Math.max(0, ticks + ticksPerFrame(frameRate) / 2), frameRate);
}

/** Where the clip before `clip` ends (0 without one) and where the one after it starts (`null` without one). */
function neighboursOf(track: TrackView, clip: ClipView): { previousEnd: number; nextStart: number | null } {
  let previousEnd = 0;
  let nextStart: number | null = null;
  for (const other of track.clips) {
    if (other.id === clip.id) {
      continue;
    }
    const otherEnd = other.startTicks + other.durationTicks;
    if (otherEnd <= clip.startTicks) {
      previousEnd = Math.max(previousEnd, otherEnd);
    } else if (other.startTicks >= clip.startTicks + clip.durationTicks) {
      nextStart = nextStart === null ? other.startTicks : Math.min(nextStart, other.startTicks);
    }
  }
  return { previousEnd, nextStart };
}
