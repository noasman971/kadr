// What shows on the canvas at a moment (decision record 0147): each title and
// each clip's picture with its place, the one drawn on top first, to select it
// with a tap on the preview and to line up what a finger moves with it.

import type { ClipOverlay, ProjectView, TitleOverlay } from "$desktop/api/types";

import * as backend from "../api/editorBackend";
import { showsPicture } from "../editing/clipMenu";
import { clipAt } from "../editing/mainTrack";
import { isOnPicture } from "../gestures/pictureGestures";
import type { PlacedPicture } from "../gestures/placeGesture.svelte";
import type { Point } from "$desktop/blur/sourceMapping";

/** A title's picture, as the preview's box holds it. */
export function placedTitle(overlay: TitleOverlay): PlacedPicture {
  return { clipId: overlay.clipId, matrix: overlay.pictureToCanvas, width: overlay.pictureWidth, height: overlay.pictureHeight };
}

/** The visible part of a clip's picture, drawn from its corner: what fingers hold. */
export function placedClip(overlay: ClipOverlay): PlacedPicture {
  const [left, top, right, bottom] = overlay.visibleSource;
  const [a, b, c, d, e, f] = overlay.sourceToCanvas;
  return {
    clipId: overlay.clipId,
    matrix: [a, b, c, d, a * left + c * top + e, b * left + d * top + f],
    width: Math.max(right - left, 1),
    height: Math.max(bottom - top, 1),
  };
}

/** Every title and picture `view` shows at `ticks`, the top one first. */
export async function elementsShownAt(view: ProjectView, ticks: number): Promise<PlacedPicture[]> {
  const clips = view.tracks
    .filter((track) => track.kind === "video" && !track.isHidden)
    .map((track) => clipAt(track, ticks))
    .filter((clip) => clip !== null);
  const placed = await Promise.all(
    clips.map(async (clip): Promise<PlacedPicture | null> => {
      try {
        if (clip.kind === "text") {
          const overlay = await backend.getTitleOverlay(clip.id, ticks);
          return overlay && placedTitle(overlay);
        }
        const overlay = showsPicture(clip) ? await backend.getClipOverlay(clip.id, ticks) : null;
        return overlay && placedClip(overlay);
      } catch {
        // One that cannot be placed is only not lined up with.
        return null;
      }
    }),
  );
  return placed.filter((picture) => picture !== null);
}

/** The top one of `elements` under canvas point `point`, thin ones reached from `reach` canvas pixels away. */
export function elementUnder(elements: PlacedPicture[], point: Point, reach: number): PlacedPicture | null {
  return (
    elements.find(({ matrix, width, height }) => {
      const scale = Math.hypot(matrix[0], matrix[1]) || 1;
      return isOnPicture(matrix, width, height, point, reach / scale);
    }) ?? null
  );
}
