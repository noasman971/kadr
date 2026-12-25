// The clips of a project view by id. A view is never changed once received (the
// next one replaces it), so its clips are listed once, however many places look
// one up. Plain, without packages: the phone imports it too.

import type { ClipView, ProjectView } from "../api/types";

const clipsOfViews = new WeakMap<ProjectView, ReadonlyMap<number, ClipView>>();

/** Every clip of `view`, by id. */
export function clipsById(view: ProjectView): ReadonlyMap<number, ClipView> {
  const known = clipsOfViews.get(view);
  if (known) {
    return known;
  }
  const clips = new Map<number, ClipView>();
  for (const track of view.tracks) {
    for (const clip of track.clips) {
      clips.set(clip.id, clip);
    }
  }
  clipsOfViews.set(view, clips);
  return clips;
}

/** The clip with id `clipId`, if it still exists. */
export function findClip(view: ProjectView, clipId: number): ClipView | undefined {
  return clipsById(view).get(clipId);
}
