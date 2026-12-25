// What shows on the canvas at a moment (decision record 0147): each title and
// each clip's picture with its place, the one drawn on top first, to select it
// with a click or a tap on the preview and to line up what is moved with it.
// Pure but for the two questions asked to the back end, which each app gives.

import type { ClipOverlay, ClipView, ProjectView, TitleOverlay, TrackView } from "../api/types";
import type { AffineMatrix, Point } from "../blur/sourceMapping";
import type { Bounds } from "./alignmentGuides";
import { isOnPicture } from "./pictureGestures";

/** A title or a clip's visible picture on the canvas: `width` × `height` pixels drawn with `matrix`. */
export interface PlacedPicture {
  clipId: number;
  matrix: AffineMatrix;
  width: number;
  height: number;
  /**
   * The rectangle around its own place on the canvas. An animation, a transition or
   * a stabilisation draws it elsewhere for a moment: this is what lines up.
   */
  resting: Bounds;
}

/** Where the back end says a title's box and a clip's picture are at a moment. */
export interface PlaceQuestions {
  getTitleOverlay(clipId: number, timeTicks: number): Promise<TitleOverlay | null>;
  getClipOverlay(clipId: number, timeTicks: number): Promise<ClipOverlay | null>;
}

/** A title's picture, as the preview's box holds it. */
export function placedTitle(overlay: TitleOverlay): PlacedPicture {
  return {
    clipId: overlay.clipId,
    matrix: overlay.pictureToCanvas,
    width: overlay.pictureWidth,
    height: overlay.pictureHeight,
    resting: restingBoundsOf(overlay),
  };
}

/** The visible part of a clip's picture, drawn from its corner: what fingers or the mouse hold. */
export function placedClip(overlay: ClipOverlay): PlacedPicture {
  const [left, top, right, bottom] = overlay.visibleSource;
  const [a, b, c, d, e, f] = overlay.sourceToCanvas;
  return {
    clipId: overlay.clipId,
    matrix: [a, b, c, d, a * left + c * top + e, b * left + d * top + f],
    width: Math.max(right - left, 1),
    height: Math.max(bottom - top, 1),
    resting: restingBoundsOf(overlay),
  };
}

function restingBoundsOf({ restingBounds: [left, top, right, bottom] }: TitleOverlay | ClipOverlay): Bounds {
  return { left, top, right, bottom };
}

/** Where `clip` is at `ticks`; `null` when it is neither a title nor a picture, or cannot be placed then. */
export async function placeOf(clip: ClipView, ticks: number, ask: PlaceQuestions): Promise<PlacedPicture | null> {
  try {
    if (clip.kind === "text") {
      const overlay = await ask.getTitleOverlay(clip.id, ticks);
      return overlay && placedTitle(overlay);
    }
    const overlay = clip.hasPicture && clip.kind !== "subtitle" ? await ask.getClipOverlay(clip.id, ticks) : null;
    return overlay && placedClip(overlay);
  } catch {
    // One that cannot be placed is only not held, nor lined up with.
    return null;
  }
}

/** Every title and picture `view` shows at `ticks`, the top one first. */
export async function elementsShownAt(view: ProjectView, ticks: number, ask: PlaceQuestions): Promise<PlacedPicture[]> {
  const clips = view.tracks
    .filter((track) => track.kind === "video" && !track.isHidden)
    .map((track) => clipShownBy(track, ticks))
    .filter((clip) => clip !== undefined);
  const placed = await Promise.all(clips.map((clip) => placeOf(clip, ticks, ask)));
  return placed.filter((picture) => picture !== null);
}

/** The clip `track` shows at `ticks` (a clip's end belongs to the next one). */
function clipShownBy(track: TrackView, ticks: number): ClipView | undefined {
  return track.clips.find((clip) => clip.startTicks <= ticks && ticks < clip.startTicks + clip.durationTicks);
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
