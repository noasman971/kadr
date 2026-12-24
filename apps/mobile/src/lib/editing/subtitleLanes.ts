// The touch timeline's subtitle lanes (phase 9i): each subtitle track of the
// project is a lane above the main track, and its cues are blocks a finger
// selects, whose edges it moves, whose words it changes, and which it cuts or
// deletes. Pure functions of the project view and the timeline's size, so they
// are tested without a back end or a screen.

import type { ClipView, EditRequest, ProjectView, TrackView } from "$desktop/api/types";
import { snapToFrame, ticksPerFrame, type FrameRate } from "$desktop/time/ticks";

import { AUDIO_LANE_GAP, AUDIO_LANE_HEIGHT, AUDIO_LANE_STEP } from "./audioLanes";
import { clipAt, type ClipEdge } from "./mainTrack";

/** A subtitle lane's height, in CSS pixels. */
export const SUBTITLE_LANE_HEIGHT = 30;
/** The space under each subtitle lane, in CSS pixels. */
export const SUBTITLE_LANE_GAP = 4;
/** The height the timeline grows by for each subtitle lane. */
export const SUBTITLE_LANE_STEP = SUBTITLE_LANE_HEIGHT + SUBTITLE_LANE_GAP;

/** A cue and the subtitle track it is on. */
export interface CueOnTrack {
  track: TrackView;
  cue: ClipView;
}

/** Where a cue would start and end. */
export interface CueTimes {
  startTicks: number;
  endTicks: number;
}

/** The lanes of the timeline, in CSS pixels from its top. */
export interface TimelineLanes {
  /** One per subtitle track, in the order `subtitleTracksOf` gives. */
  subtitleLanes: Array<{ top: number; height: number }>;
  mainTop: number;
  mainHeight: number;
  /** One per audio track under the main track, in the order `audioTracksOf` gives (phase 9k). */
  audioLanes: Array<{ top: number; height: number }>;
}

/** What a finger at a height of the timeline is on. */
export type LaneUnderFinger =
  | { kind: "main" }
  | { kind: "subtitle"; laneIndex: number }
  | { kind: "audio"; laneIndex: number }
  | null;

/** The subtitle tracks, the top one first (the order of the project's layers). */
export function subtitleTracksOf(view: ProjectView): TrackView[] {
  return view.tracks.filter((track) => track.kind === "subtitle");
}

/** The cue `clipId` with its track; `null` when no subtitle track holds it. */
export function cueOf(view: ProjectView, clipId: number): CueOnTrack | null {
  for (const track of subtitleTracksOf(view)) {
    const cue = track.clips.find((clip) => clip.id === clipId);
    if (cue) {
      return { track, cue };
    }
  }
  return null;
}

/** The cue of `track` showing at `ticks` (a cue's end belongs to the next one). */
export function cueAt(track: TrackView, ticks: number): ClipView | null {
  return clipAt(track, ticks);
}

/**
 * The lanes of a timeline `height` CSS pixels high, under a ruler of
 * `rulerHeight`: the subtitle lanes first, then the main track, then
 * `audioLaneCount` sound lanes at the bottom (up to `bottomMargin` from it),
 * the main track filling what is left.
 */
export function timelineLanesOf(
  subtitleLaneCount: number,
  height: number,
  rulerHeight: number,
  bottomMargin: number,
  audioLaneCount = 0,
): TimelineLanes {
  const firstTop = rulerHeight + 8;
  const subtitleLanes = Array.from({ length: subtitleLaneCount }, (_, index) => ({
    top: firstTop + index * SUBTITLE_LANE_STEP,
    height: SUBTITLE_LANE_HEIGHT,
  }));
  const mainTop = firstTop + subtitleLaneCount * SUBTITLE_LANE_STEP;
  const mainHeight = Math.max(0, height - mainTop - bottomMargin - audioLaneCount * AUDIO_LANE_STEP);
  const audioLanes = Array.from({ length: audioLaneCount }, (_, index) => ({
    top: mainTop + mainHeight + AUDIO_LANE_GAP + index * AUDIO_LANE_STEP,
    height: AUDIO_LANE_HEIGHT,
  }));
  return { subtitleLanes, mainTop, mainHeight, audioLanes };
}

/**
 * The lane under a finger at `y`: a subtitle lane (with half the gap around it,
 * so a finger a little off still reaches it), a sound lane under the main
 * track (the same), the main track between them, or `null` on the ruler.
 */
export function laneUnderFinger(y: number, lanes: TimelineLanes): LaneUnderFinger {
  const reach = SUBTITLE_LANE_GAP / 2;
  const index = lanes.subtitleLanes.findIndex((lane) => y >= lane.top - reach && y < lane.top + lane.height + reach);
  if (index >= 0) {
    return { kind: "subtitle", laneIndex: index };
  }
  const audioReach = AUDIO_LANE_GAP / 2;
  const audioIndex = lanes.audioLanes.findIndex((lane) => y >= lane.top - audioReach && y < lane.top + lane.height + audioReach);
  if (audioIndex >= 0) {
    return { kind: "audio", laneIndex: audioIndex };
  }
  const lastAudioLane = lanes.audioLanes[lanes.audioLanes.length - 1];
  if (lastAudioLane && y >= lastAudioLane.top + lastAudioLane.height) {
    return { kind: "audio", laneIndex: lanes.audioLanes.length - 1 };
  }
  const firstTop = lanes.subtitleLanes[0]?.top ?? lanes.mainTop;
  if (y < firstTop - reach) {
    return null;
  }
  return { kind: "main" };
}

/**
 * Where `cue` would start and end once its `edge` moved by `movedTicks` along
 * the timeline (rightwards positive): on a frame's start, at least one frame
 * long, never over the cue before or after it on `track` (the engine refuses
 * overlapping cues), never before the timeline's start, and never past
 * `latestEndTicks` (the project's end, so a drag does not make it longer).
 * `isExact` keeps the moment itself: another clip's edge, which may be between
 * two frames.
 */
export function cueTimesAfterTrim(
  track: TrackView,
  cue: ClipView,
  edge: ClipEdge,
  movedTicks: number,
  frameRate: FrameRate,
  latestEndTicks: number,
  isExact = false,
): CueTimes {
  const oneFrame = ticksPerFrame(frameRate);
  const startTicks = cue.startTicks;
  const endTicks = cue.startTicks + cue.durationTicks;
  // Transcribed cues rarely sit on frame starts: an edge barely moved stays put.
  if (!isExact && Math.abs(movedTicks) < oneFrame / 2) {
    return { startTicks, endTicks };
  }
  const { previousEnd, nextStart } = neighboursOf(track, cue);
  if (edge === "start") {
    const wanted = isExact ? startTicks + movedTicks : nearestFrameStart(startTicks + movedTicks, frameRate);
    const latest = Math.max(previousEnd, endTicks - oneFrame);
    return { startTicks: Math.min(Math.max(wanted, previousEnd), latest), endTicks };
  }
  const wanted = isExact ? endTicks + movedTicks : nearestFrameStart(endTicks + movedTicks, frameRate);
  const latest = Math.min(nextStart ?? Number.POSITIVE_INFINITY, Math.max(latestEndTicks, endTicks));
  const earliest = Math.min(startTicks + oneFrame, latest);
  return { startTicks, endTicks: Math.max(Math.min(wanted, latest), earliest) };
}

/** The request that gives `cue` the times `times`, naming only the edge that moved; `null` when none did. */
export function cueTimingRequestOf(cue: ClipView, times: CueTimes): EditRequest | null {
  const changes: { startTicks?: number; endTicks?: number } = {};
  if (times.startTicks !== cue.startTicks) {
    changes.startTicks = times.startTicks;
  }
  if (times.endTicks !== cue.startTicks + cue.durationTicks) {
    changes.endTicks = times.endTicks;
  }
  if (changes.startTicks === undefined && changes.endTicks === undefined) {
    return null;
  }
  return { type: "setSubtitleCue", clipId: cue.id, changes };
}

/**
 * The request that gives `cue` the words `text`; `null` when they are the same
 * or empty (a cue without words is deleted instead).
 */
export function cueTextRequestOf(cue: ClipView, text: string): EditRequest | null {
  if (text.trim() === "" || text === (cue.cueText ?? "")) {
    return null;
  }
  return { type: "setSubtitleCue", clipId: cue.id, changes: { text } };
}

/** The request that deletes a cue: the later cues stay where they are. */
export function removeCueRequestOf(clipId: number): EditRequest {
  return { type: "removeClips", clipIds: [clipId] };
}

/**
 * The request that cuts `cue` in two at the frame the playhead shows (the
 * engine shares its words between the halves, at the space nearest to the
 * cut's place in time); `null` when the playhead is not inside it.
 */
export function splitCueRequestAt(cue: ClipView, playheadTicks: number, frameRate: FrameRate): EditRequest | null {
  const time = snapToFrame(playheadTicks, frameRate);
  if (time <= cue.startTicks || time >= cue.startTicks + cue.durationTicks) {
    return null;
  }
  return { type: "splitClips", clipIds: [cue.id], timeTicks: time };
}

/** The frame start nearest to `ticks`, never before the timeline's start. */
function nearestFrameStart(ticks: number, frameRate: FrameRate): number {
  return snapToFrame(Math.max(0, ticks + ticksPerFrame(frameRate) / 2), frameRate);
}

/** Where the cue before `cue` ends (0 without one) and where the one after it starts (`null` without one). */
function neighboursOf(track: TrackView, cue: ClipView): { previousEnd: number; nextStart: number | null } {
  let previousEnd = 0;
  let nextStart: number | null = null;
  for (const other of track.clips) {
    if (other.id === cue.id) {
      continue;
    }
    const otherEnd = other.startTicks + other.durationTicks;
    if (otherEnd <= cue.startTicks) {
      previousEnd = Math.max(previousEnd, otherEnd);
    } else if (other.startTicks >= cue.startTicks + cue.durationTicks) {
      nextStart = nextStart === null ? other.startTicks : Math.min(nextStart, other.startTicks);
    }
  }
  return { previousEnd, nextStart };
}
