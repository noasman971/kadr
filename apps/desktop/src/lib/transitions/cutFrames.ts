// Which moments of which files both apps' transition tiles show: the last
// picture before the edge and the first one after it, asked as the timeline's
// thumbnails are. Pure functions of the project view.

import type { ClipEdgeName, ClipView, ProjectView } from "../api/types";
import { sourceTicksAt } from "../time/clipSourceTime";
import { TICKS_PER_SECOND } from "../time/ticks";
import { neighbourAtEdge } from "./transitions";

/** Moments are rounded to this, so that a small change of the cut asks for no new picture. */
const TIME_STEP_TICKS = TICKS_PER_SECOND / 5;
/** The longest side asked, over the shorter one: a longer picture is asked smaller. */
const LONGEST_PROPORTION = 2.4;

/** One picture of a file. */
export interface FrameOfFile {
  mediaId: number;
  filePath: string;
  sourceTimeTicks: number;
  /** The longer side of the picture over its shorter one. */
  proportion: number;
}

/** The pictures on each side of an edge; `null` where there is none. */
export interface FramesAtEdge {
  leaving: FrameOfFile | null;
  arriving: FrameOfFile | null;
}

/** The pictures on each side of `edge` of `clip`. */
export function framesAtEdge(view: ProjectView, clip: ClipView, edge: ClipEdgeName): FramesAtEdge {
  const neighbour = neighbourAtEdge(view, clip, edge);
  const [before, after] = edge === "start" ? [neighbour, clip] : [clip, neighbour];
  return {
    leaving: before ? frameOf(view, before, "end") : null,
    arriving: after ? frameOf(view, after, "start") : null,
  };
}

function frameOf(view: ProjectView, clip: ClipView, edge: ClipEdgeName): FrameOfFile | null {
  const media = view.media.find((item) => item.id === clip.mediaId);
  if (!media || !clip.hasPicture) {
    return null;
  }
  const isStill = clip.kind === "image" || clip.kind === "freezeFrame";
  const wanted = isStill ? (clip.sourceStartTicks ?? 0) : sourceTicksAt(clip, edge === "start" ? 0 : clip.durationTicks);
  const lowest = clip.sourceStartTicks ?? 0;
  const highest = Math.max(lowest, (clip.sourceEndTicks ?? lowest) - 1);
  const rounded = Math.round(wanted / TIME_STEP_TICKS) * TIME_STEP_TICKS;
  const [width, height] = [media.width || 1, media.height || 1];
  return {
    mediaId: media.id,
    filePath: media.filePath,
    sourceTimeTicks: isStill ? lowest : Math.min(Math.max(rounded, lowest), highest),
    proportion: Math.min(Math.max(width / height, height / width), LONGEST_PROPORTION),
  };
}
