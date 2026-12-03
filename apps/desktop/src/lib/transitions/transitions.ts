// Transitions as the interface shows them (decision records 0050 and 0058).
//
// A transition at a cut is the entry of the clip after it: the end of a clip
// whose `transitions.nextClipId` is set shows that clip's entry, so that a cut
// has one transition whichever of its two clips is selected.

import type {
  ClipEdgeName,
  ClipView,
  ProjectView,
  TransitionDirection,
  TransitionKind,
  TransitionView,
} from "../api/types";

/** Every kind, in the order the inspector offers them. */
export const TRANSITION_KINDS: TransitionKind[] = ["fade", "slide", "zoom"];

/** The directions a kind takes, the default first; none for a fade. */
export function directionsFor(kind: TransitionKind): TransitionDirection[] {
  switch (kind) {
    case "slide":
      return ["left", "right", "up", "down"];
    case "zoom":
      return ["in", "out"];
    default:
      return [];
  }
}

function findClip(view: ProjectView, clipId: number): ClipView | undefined {
  for (const track of view.tracks) {
    const found = track.clips.find((clip) => clip.id === clipId);
    if (found) {
      return found;
    }
  }
  return undefined;
}

/** The clip on the other side of the cut at `edge`, if that edge is a cut. */
export function neighbourAtEdge(view: ProjectView, clip: ClipView, edge: ClipEdgeName): ClipView | undefined {
  const neighbourId = edge === "start" ? clip.transitions.previousClipId : clip.transitions.nextClipId;
  return neighbourId === null ? undefined : findClip(view, neighbourId);
}

/** The transition shown at `edge` of `clip`, wherever the project stores it. */
export function transitionAtEdge(view: ProjectView, clip: ClipView, edge: ClipEdgeName): TransitionView | null {
  if (edge === "start") {
    return clip.transitions.entry;
  }
  const next = neighbourAtEdge(view, clip, "end");
  return next ? next.transitions.entry : clip.transitions.exit;
}

/**
 * How long an entry and an exit really last on a clip of `clipTicks`: as set,
 * unless together they are longer than the clip; then both are shortened in
 * proportion (`kadr_core::transition::fitted_edge_durations`).
 */
export function fittedEdgeTicks(entryTicks: number, exitTicks: number, clipTicks: number): [number, number] {
  const total = entryTicks + exitTicks;
  if (total <= clipTicks || total === 0) {
    return [entryTicks, exitTicks];
  }
  return [(entryTicks * clipTicks) / total, (exitTicks * clipTicks) / total];
}

/** A transition drawn on a timeline clip. */
export interface TransitionMark {
  edge: ClipEdgeName;
  transition: TransitionView;
  /** Pixels from the clip's left edge. */
  left: number;
  width: number;
}

/** The marks of a clip's own entry and exit transitions, in pixels. */
export function transitionMarksOf(clip: ClipView, pixelsPerTick: number): TransitionMark[] {
  const { entry, exit } = clip.transitions;
  const [entryTicks, exitTicks] = fittedEdgeTicks(
    entry?.durationTicks ?? 0,
    exit?.durationTicks ?? 0,
    clip.durationTicks,
  );
  const clipWidth = clip.durationTicks * pixelsPerTick;
  const marks: TransitionMark[] = [];
  if (entry && entryTicks > 0) {
    marks.push({ edge: "start", transition: entry, left: 0, width: entryTicks * pixelsPerTick });
  }
  if (exit && exitTicks > 0) {
    const width = exitTicks * pixelsPerTick;
    marks.push({ edge: "end", transition: exit, left: clipWidth - width, width });
  }
  return marks;
}
