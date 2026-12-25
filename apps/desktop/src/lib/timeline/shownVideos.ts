// Which videos the timeline shows at a moment, for the preview.

import type { ProjectView } from "../api/types";

/**
 * Whether a video shown at `timeTicks` is read from its original file, where a jump
 * takes a while: `hasReadyProxy` says which files are read from a proxy instead.
 */
export function showsVideoWithoutProxy(
  view: Pick<ProjectView, "tracks" | "media">,
  timeTicks: number,
  hasReadyProxy: (filePath: string) => boolean,
): boolean {
  const filePathOf = (mediaId: number | null) => view.media.find((media) => media.id === mediaId)?.filePath;
  return view.tracks.some((track) =>
    track.clips.some((clip) => {
      const isShown = clip.startTicks <= timeTicks && timeTicks < clip.startTicks + clip.durationTicks;
      if (!isShown || clip.kind !== "video") {
        return false;
      }
      const filePath = filePathOf(clip.mediaId);
      return filePath !== undefined && !hasReadyProxy(filePath);
    }),
  );
}
