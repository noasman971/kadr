// Transitions as the interface shows them (decision records 0050 and 0058).
//
// A transition at a cut is the entry of the clip after it: the end of a clip
// whose `transitions.nextClipId` is set shows that clip's entry, so that a cut
// has one transition whichever of its two clips is selected.
//
// The styles, their directions and their categories are listed here once, for
// both apps (decision record 0154): the phone imports this file, so it imports
// no package. The back end has the same list (`kadr_core::transition_style`),
// and a test of `kadr-app-backend` compares the two.

import type {
  ClipEdgeName,
  ClipView,
  ProjectView,
  TransitionDirection,
  TransitionKind,
  TransitionView,
} from "../api/types";

/** A group of styles in the lists of both apps; its name is `transitions.category.<category>`. */
export type TransitionCategory = "basic" | "movement" | "blur" | "light" | "shapes" | "effects";

const FOUR_WAYS: readonly TransitionDirection[] = ["left", "right", "up", "down"];
const IN_OR_OUT: readonly TransitionDirection[] = ["in", "out"];
const TWO_AXES: readonly TransitionDirection[] = ["horizontal", "vertical"];
const NO_DIRECTION: readonly TransitionDirection[] = [];

/** The styles of each category with the directions they take, the default one first. */
const STYLES: Record<TransitionCategory, Partial<Record<TransitionKind, readonly TransitionDirection[]>>> = {
  basic: {
    fade: NO_DIRECTION,
    dipToBlack: NO_DIRECTION,
    dipToWhite: NO_DIRECTION,
  },
  movement: {
    slide: FOUR_WAYS,
    zoom: IN_OR_OUT,
    cover: FOUR_WAYS,
    reveal: FOUR_WAYS,
    stretch: FOUR_WAYS,
    spin: NO_DIRECTION,
    shrink: NO_DIRECTION,
  },
  blur: {
    blurDissolve: NO_DIRECTION,
    zoomBlur: IN_OR_OUT,
    whipPan: FOUR_WAYS,
  },
  light: {
    whiteFlash: NO_DIRECTION,
    lightFade: NO_DIRECTION,
    filmBurn: NO_DIRECTION,
  },
  shapes: {
    wipe: FOUR_WAYS,
    diagonalWipe: FOUR_WAYS,
    circleOpen: NO_DIRECTION,
    circleClose: NO_DIRECTION,
    diamond: NO_DIRECTION,
    clockWipe: NO_DIRECTION,
    blinds: TWO_AXES,
    splitDoors: TWO_AXES,
    slices: NO_DIRECTION,
    blink: NO_DIRECTION,
  },
  effects: {
    pixelate: NO_DIRECTION,
    glitch: NO_DIRECTION,
    noiseDissolve: NO_DIRECTION,
    vapourWipe: FOUR_WAYS,
    wave: FOUR_WAYS,
    heatHaze: NO_DIRECTION,
    shake: NO_DIRECTION,
  },
};

/** The categories in display order, each with its kinds. */
export const TRANSITION_CATEGORIES: { category: TransitionCategory; kinds: TransitionKind[] }[] = (
  Object.keys(STYLES) as TransitionCategory[]
).map((category) => ({ category, kinds: Object.keys(STYLES[category]) as TransitionKind[] }));

/** Every kind, category after category. */
export const TRANSITION_KINDS: TransitionKind[] = TRANSITION_CATEGORIES.flatMap(({ kinds }) => kinds);

/** The category a kind is listed in. */
export function categoryOf(kind: TransitionKind): TransitionCategory {
  return TRANSITION_CATEGORIES.find(({ kinds }) => kinds.includes(kind))?.category ?? "basic";
}

/** The directions a kind takes, the default first; none for a fade. */
export function directionsFor(kind: TransitionKind): TransitionDirection[] {
  return [...(STYLES[categoryOf(kind)][kind] ?? NO_DIRECTION)];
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

/** Shorter than this, what a file has left past a cut counts as nothing (0.04 s). */
const SHORTEST_HANDLE_TICKS = 28_224_000;

/**
 * The longest transition the computer's inspector proposes at `edge` without
 * holding a picture: as long as the clip before the cut goes on past it.
 * `null` when only the engine's own maximum applies: a free edge, a photo
 * before the cut, or a clip with nothing left, whose last picture is then held
 * (and said so). The phone borrows pictures instead: its limit is
 * `transitions.longestTransitionTicks`.
 */
export function longestTicksWithoutHolding(view: ProjectView, clip: ClipView, edge: ClipEdgeName): number | null {
  const clipAfterCut = edge === "start" ? clip : neighbourAtEdge(view, clip, "end");
  const handle = clipAfterCut?.transitions.handleTicks ?? null;
  return handle !== null && handle >= SHORTEST_HANDLE_TICKS ? handle : null;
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
