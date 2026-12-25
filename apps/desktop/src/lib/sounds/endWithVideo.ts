// Ending a sound with the video (`fitSoundToVideo`): when a menu offers it.

import type { ClipView, ProjectView } from "../api/types";

type TimeRange = Pick<ClipView, "startTicks" | "durationTicks">;

function endOf(clip: TimeRange): number {
  return clip.startTicks + clip.durationTicks;
}

/** Whether `clip` goes on after the last picture: the video would end with a black picture. */
export function outlastsTheVideo(view: Pick<ProjectView, "tracks">, clip: TimeRange): boolean {
  const pictures = view.tracks.filter((track) => track.kind === "video").flatMap((track) => track.clips);
  const videoEnd = Math.max(0, ...pictures.map(endOf));
  return clip.startTicks < videoEnd && endOf(clip) > videoEnd;
}
