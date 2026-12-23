// The touch timeline's sound lanes and where new media goes (phase 9k,
// decision record 0141): each audio track is a lane under the main track whose
// clips (music, extracted sound) a finger moves and trims freely, without
// moving the others; *Add* inserts a video or a photo at the main track's cut
// nearest the playhead, and *Music* starts the sound at the playhead. Pure
// functions of the project view, tested without a back end or a screen.

import type { ClipView, EditRequest, ProjectView, TrackView } from "$desktop/api/types";
import { snapToFrame, ticksPerFrame, type FrameRate } from "$desktop/time/ticks";

import type { MediaPlacement } from "../api/editorBackend";
import { clipAt, frameRateOf, mainTrackOf, type ClipEdge } from "./mainTrack";

/** A sound lane's height, in CSS pixels. */
export const AUDIO_LANE_HEIGHT = 30;
/** The space above each sound lane, in CSS pixels. */
export const AUDIO_LANE_GAP = 4;
/** The height the timeline grows by for each sound lane. */
export const AUDIO_LANE_STEP = AUDIO_LANE_HEIGHT + AUDIO_LANE_GAP;

/** A sound clip and the audio track it is on. */
export interface AudioClipOnTrack {
  track: TrackView;
  clip: ClipView;
}

/** Where a sound clip would start and end. */
export interface ClipTimes {
  startTicks: number;
  endTicks: number;
}

/** The audio tracks, in the project's display order. */
export function audioTracksOf(view: ProjectView): TrackView[] {
  return view.tracks.filter((track) => track.kind === "audio");
}

/** The sound clip `clipId` with its track; `null` when no audio track holds it. */
export function audioClipOf(view: ProjectView, clipId: number): AudioClipOnTrack | null {
  for (const track of audioTracksOf(view)) {
    const clip = track.clips.find((candidate) => candidate.id === clipId);
    if (clip) {
      return { track, clip };
    }
  }
  return null;
}

/** The clips of `track` in time order. */
function inTimeOrder(track: TrackView): ClipView[] {
  return [...track.clips].sort((first, second) => first.startTicks - second.startTicks);
}

function endOf(clip: ClipView): number {
  return clip.startTicks + clip.durationTicks;
}

/**
 * Where *Add* puts a video or a photo: at the main track's cut nearest the
 * playhead (before the clip under it when the playhead is in its first half,
 * after it otherwise), or after the last clip.
 */
export function insertionAt(view: ProjectView, playheadTicks: number): MediaPlacement {
  const track = mainTrackOf(view);
  if (!track) {
    return { kind: "insertedBefore", clipId: null };
  }
  const clips = inTimeOrder(track);
  const under = clipAt(track, playheadTicks);
  const nextFrom = (ticks: number) => clips.find((clip) => clip.startTicks >= ticks)?.id ?? null;
  if (!under) {
    return { kind: "insertedBefore", clipId: nextFrom(playheadTicks) };
  }
  if (playheadTicks - under.startTicks <= endOf(under) - playheadTicks) {
    return { kind: "insertedBefore", clipId: under.id };
  }
  return { kind: "insertedBefore", clipId: nextFrom(endOf(under)) };
}

/**
 * Where *Music* puts a sound: at the playhead's frame, on the first sound lane
 * with nothing at or after that moment, or on a new lane.
 */
export function musicPlacementAt(view: ProjectView, playheadTicks: number): MediaPlacement {
  const startTicks = snapToFrame(Math.max(0, playheadTicks), frameRateOf(view));
  const track = audioTracksOf(view).find((candidate) => candidate.clips.every((clip) => endOf(clip) <= startTicks));
  return { kind: "at", trackId: track?.id ?? null, startTicks };
}

/**
 * Where a sound clip starts once moved by `movedTicks` along its lane: on a
 * frame's start, never before the timeline's start, and never over the clips
 * before or after it (a finger stops at its neighbours). `isExact` keeps the
 * moment itself: another clip's edge, which may be between two frames.
 */
export function audioStartAfterMove(
  track: TrackView,
  clip: ClipView,
  movedTicks: number,
  frameRate: FrameRate,
  isExact = false,
): number {
  const others = track.clips.filter((other) => other.id !== clip.id);
  const earliest = Math.max(0, ...others.filter((other) => other.startTicks < clip.startTicks).map(endOf));
  const latest = Math.min(
    Number.POSITIVE_INFINITY,
    ...others.filter((other) => other.startTicks > clip.startTicks).map((other) => other.startTicks - clip.durationTicks),
  );
  const moved = Math.max(0, clip.startTicks + movedTicks);
  const wanted = isExact ? moved : snapToFrame(moved, frameRate);
  return Math.min(Math.max(wanted, earliest), latest);
}

/**
 * Where a sound clip would start and end once its `edge` moved by
 * `movedTicks`: on a frame's start, at least one frame long, never past either
 * end of its file (at its speed), and never over its neighbours on its lane.
 * `isExact` keeps the moment itself, as for a move.
 */
export function audioTimesAfterTrim(
  track: TrackView,
  clip: ClipView,
  edge: ClipEdge,
  movedTicks: number,
  frameRate: FrameRate,
  isExact = false,
): ClipTimes {
  const frame = ticksPerFrame(frameRate);
  const speed = clip.speed > 0 ? clip.speed : 1;
  const others = track.clips.filter((other) => other.id !== clip.id);
  const start = clip.startTicks;
  const end = endOf(clip);
  if (edge === "start") {
    const fileBefore = (clip.sourceStartTicks ?? 0) / speed;
    const earliest = Math.max(0, start - fileBefore, ...others.filter((other) => other.startTicks < start).map(endOf));
    const wanted = isExact ? start + movedTicks : snapToFrame(start + movedTicks, frameRate);
    return { startTicks: Math.min(Math.max(wanted, earliest), end - frame), endTicks: end };
  }
  const fileAfter =
    clip.sourceDurationTicks !== null && clip.sourceEndTicks !== null
      ? (clip.sourceDurationTicks - clip.sourceEndTicks) / speed
      : Number.POSITIVE_INFINITY;
  const latest = Math.min(
    end + fileAfter,
    ...others.filter((other) => other.startTicks >= end).map((other) => other.startTicks),
  );
  const wanted = isExact ? end + movedTicks : snapToFrame(end + movedTicks, frameRate);
  return { startTicks: start, endTicks: Math.max(Math.min(wanted, latest), start + frame) };
}

/** The request that moves a sound clip to `startTicks` on its lane; `null` when it stays. */
export function audioMoveRequestOf(clip: ClipView, startTicks: number): EditRequest | null {
  if (startTicks === clip.startTicks) {
    return null;
  }
  return { type: "moveClip", clipId: clip.id, trackId: clip.trackId, startTicks };
}

/** The request that trims a sound clip to `times`; `null` when nothing changes. */
export function audioTrimRequestOf(clip: ClipView, edge: ClipEdge, times: ClipTimes): EditRequest | null {
  const timeTicks = edge === "start" ? times.startTicks : times.endTicks;
  const current = edge === "start" ? clip.startTicks : endOf(clip);
  if (timeTicks === current) {
    return null;
  }
  return { type: "trimClip", clipId: clip.id, edge, timeTicks };
}

/** The request that deletes a sound clip, the rest of its lane staying where it is. */
export function audioDeleteRequestOf(clipId: number): EditRequest {
  return { type: "removeClips", clipIds: [clipId], closeGaps: false };
}
