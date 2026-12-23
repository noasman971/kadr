// The mobile editor's gestures on its magnetic main track (decision record
// 0047), as edit requests the shared back end runs: split at the playhead,
// trim an edge with the rest of the track following, delete and close the gap.
// Pure functions of the project view, so they are tested without a back end.

import type { ClipView, EditRequest, ProjectView, TrackView } from "$desktop/api/types";
import { snapToFrame, ticksOfFrame, ticksPerFrame, type FrameRate } from "$desktop/time/ticks";

/** Which edge of a clip a trim moves. */
export type ClipEdge = "start" | "end";

/** The project's frame rate. */
export function frameRateOf(view: ProjectView): FrameRate {
  return { numerator: view.settings.frameRateNumerator, denominator: view.settings.frameRateDenominator };
}

/**
 * Where the playhead stops at the latest: the start of the project's last
 * frame (0 for an empty project). The playhead is always on a frame's start,
 * so the preview shows the frame the export writes there: a time just before
 * the end showed the next frame of the file.
 */
export function lastFrameStartOf(view: ProjectView): number {
  if (view.durationTicks <= 0) {
    return 0;
  }
  const frameRate = frameRateOf(view);
  return snapToFrame(view.durationTicks - 1, frameRate);
}

/**
 * The track the touch timeline edits: the bottom video track (the picture
 * under every other), the only one a project made on the phone has.
 */
export function mainTrackOf(view: ProjectView): TrackView | null {
  const videoTracks = view.tracks.filter((track) => track.kind === "video");
  return videoTracks[videoTracks.length - 1] ?? null;
}

/** The clip of `track` showing at `ticks` (a clip's end belongs to the next one). */
export function clipAt(track: TrackView, ticks: number): ClipView | null {
  return track.clips.find((clip) => clip.startTicks <= ticks && ticks < clip.startTicks + clip.durationTicks) ?? null;
}

/** The clip `clipId` of `track`. */
export function clipOf(track: TrackView, clipId: number): ClipView | null {
  return track.clips.find((clip) => clip.id === clipId) ?? null;
}

/**
 * The request that cuts the main track's clip under the playhead in two, at
 * the frame the playhead shows; `null` when there is nothing to cut there (no
 * clip, or the playhead on a clip's first frame).
 */
export function splitRequestAt(view: ProjectView, playheadTicks: number): EditRequest | null {
  const track = mainTrackOf(view);
  if (!track) {
    return null;
  }
  const time = snapToFrame(playheadTicks, frameRateOf(view));
  const clip = clipAt(track, time);
  if (!clip || time <= clip.startTicks) {
    return null;
  }
  return { type: "splitClips", clipIds: [clip.id], timeTicks: time };
}

/** The request that deletes a clip and closes the gap it leaves. */
export function deleteRequestOf(clipId: number): EditRequest {
  return { type: "removeClips", clipIds: [clipId], closeGaps: true };
}

/**
 * The duration `clip` would have once its `edge` moved by `movedTicks` along
 * the timeline (rightwards positive), in whole frames, at least one frame long
 * and within what its file holds before and after the part it shows. `isExact`
 * keeps the moment itself: another clip's edge, which may be between two frames.
 */
export function durationAfterTrim(
  clip: ClipView,
  edge: ClipEdge,
  movedTicks: number,
  frameRate: FrameRate,
  isExact = false,
): number {
  const oneFrame = ticksPerFrame(frameRate);
  const wanted = edge === "start" ? clip.durationTicks - movedTicks : clip.durationTicks + movedTicks;
  const longest = clip.durationTicks + uncoveredTicksBeyond(clip, edge);
  const snapped = isExact ? wanted : ticksOfFrame(Math.round(wanted / oneFrame), frameRate);
  return Math.min(Math.max(snapped, oneFrame), Math.max(longest, oneFrame));
}

/**
 * The request that trims `clip`'s `edge` so the clip lasts `durationTicks`,
 * the later clips of the track following; `null` when nothing would change.
 */
export function rippleTrimRequestOf(clip: ClipView, edge: ClipEdge, durationTicks: number): EditRequest | null {
  if (durationTicks === clip.durationTicks) {
    return null;
  }
  return { type: "rippleTrimClip", clipId: clip.id, edge, durationTicks };
}

/**
 * How much longer the clip can grow at `edge`, in timeline ticks: the file
 * before the part shown (start) or after it (end), at the clip's speed. A clip
 * without a file range (a title) or played backwards or along a curve cannot
 * grow from the phone yet.
 */
function uncoveredTicksBeyond(clip: ClipView, edge: ClipEdge): number {
  const { sourceStartTicks, sourceEndTicks, sourceDurationTicks } = clip;
  if (
    sourceStartTicks === null ||
    sourceEndTicks === null ||
    sourceDurationTicks === null ||
    clip.direction !== "forward" ||
    clip.speedCurve !== null ||
    clip.speed <= 0
  ) {
    return 0;
  }
  const fileTicks = edge === "start" ? sourceStartTicks : sourceDurationTicks - sourceEndTicks;
  return Math.max(0, Math.floor(fileTicks / clip.speed));
}
