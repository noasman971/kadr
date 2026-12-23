// The magnet of the touch timeline (decision record 0148): an edge a finger
// moves lands on the edges of the other clips, whatever their track, on the
// playhead and on the beats; it holds there until the finger is clearly
// further, a line shows the moment, and the phone clicks once. What lands is
// exactly on that moment, not on the frame next to it: a title that ends with
// the video ends with it. Pure but for the click, tested without a screen.

import type { ClipView, ProjectView } from "$desktop/api/types";
import { ticksPerFrame } from "$desktop/time/ticks";

import { frameRateOf, mainTrackOf, type ClipEdge } from "../editing/mainTrack";
import { ticksOfMove } from "../editing/touchTimeline";
import { hapticLand } from "./haptics";

/** An edge this close to a moment (CSS pixels) lands on it. */
export const LANDING_REACH_IN_CSS_PIXELS = 9;
/** It stays there until the finger is this far from it (CSS pixels). */
export const HOLD_REACH_IN_CSS_PIXELS = 16;
/** Beats closer to each other than this (CSS pixels) would hold an edge all along. */
const SMALLEST_BEAT_GAP_IN_CSS_PIXELS = 28;

/** Where a clip starts and ends. */
interface Times {
  startTicks: number;
  endTicks: number;
}

/** What a finger moves: a clip as it was when the finger took it, and which of its edges go with the finger. */
export interface MovedEdges {
  clip: ClipView;
  /** One edge for a trim, both for a move. */
  edges: ClipEdge[];
}

/** The timeline as the finger sees it. */
export interface MagnetPlace {
  view: ProjectView;
  playheadTicks: number;
  pixelsPerSecond: number;
}

/**
 * The moments less than `reachTicks` away from one of `positions` that an edge
 * of `moved` may land on, those that count most first: of two less than a frame
 * apart, only the first is kept (the playhead on the last frame would otherwise
 * hold a title one frame before the end of the video).
 */
export function momentsNear(moved: MovedEdges, place: MagnetPlace, positions: number[], reachTicks: number): number[] {
  const { view, playheadTicks, pixelsPerSecond } = place;
  const mainTrack = mainTrackOf(view);
  const isOnMainTrack = moved.clip.trackId === mainTrack?.id;
  const moments: number[] = [];
  const beats: number[] = [];
  // The start of a main-track clip closes up once let go: only what shows at the playhead tells where to cut.
  if (!isOnMainTrack || !moved.edges.includes("start")) {
    // The other clips of the main track move with the edge.
    const others = isOnMainTrack ? [] : (mainTrack?.clips ?? []);
    const otherTracks = view.tracks.filter((track) => track.id !== mainTrack?.id);
    moments.push(0);
    for (const clip of [...others, ...otherTracks.flatMap((track) => track.clips)]) {
      if (clip.id !== moved.clip.id) {
        moments.push(clip.startTicks, clip.startTicks + clip.durationTicks);
        beats.push(...beatsToLandOn(clip, pixelsPerSecond));
      }
    }
  }
  moments.push(playheadTicks, ...beats);

  const oneFrame = ticksPerFrame(frameRateOf(view));
  const kept: number[] = [];
  for (const moment of moments) {
    const isNear = positions.some((position) => Math.abs(position - moment) <= reachTicks + oneFrame);
    if (isNear && kept.every((other) => Math.abs(other - moment) > oneFrame)) {
      kept.push(moment);
    }
  }
  return kept;
}

/** The beats of `clip` on the timeline, none when they are too close together at this zoom. */
function beatsToLandOn(clip: ClipView, pixelsPerSecond: number): number[] {
  const ticks = clip.beats?.beatTicks ?? [];
  const first = ticks[0];
  const last = ticks[ticks.length - 1];
  if (first === undefined || last === undefined) {
    return [];
  }
  const gap = ticks.length > 1 ? (last - first) / (ticks.length - 1) : Number.POSITIVE_INFINITY;
  return gap >= ticksOfMove(SMALLEST_BEAT_GAP_IN_CSS_PIXELS, pixelsPerSecond) ? ticks : [];
}

/** One drag of an edge, or of a whole clip. */
export class EdgeMagnet {
  /** The moment an edge is held on now: a line shows it (`null`: none). */
  landedAt: number | null = null;
  private heldEdge: ClipEdge | null = null;
  /** The finger went further than the reach once: an edge does not land where it already was. */
  private hasLeft = false;

  constructor(private readonly click: () => void = hapticLand) {}

  /**
   * What the finger that moved by `movedTicks` gives: `timesAfter` for the move
   * that puts an edge exactly on a moment (`isExact`) when one is close, for
   * the finger's own move otherwise. A moment the clip cannot reach (its file
   * ends before, another clip is in the way) does not hold it.
   */
  pull<T extends Times>(
    moved: MovedEdges,
    place: MagnetPlace,
    movedTicks: number,
    timesAfter: (movedTicks: number, isExact: boolean) => T,
  ): T {
    const reach = ticksOfMove(LANDING_REACH_IN_CSS_PIXELS, place.pixelsPerSecond);
    const hold = ticksOfMove(HOLD_REACH_IN_CSS_PIXELS, place.pixelsPerSecond);
    this.hasLeft = this.hasLeft || Math.abs(movedTicks) > reach;
    if (this.hasLeft) {
      const edges = moved.edges.map((edge) => ({ edge, from: positionOf(moved.clip, edge) }));
      const positions = edges.map(({ from }) => from + movedTicks);
      const candidates = momentsNear(moved, place, positions, hold)
        .flatMap((moment) => edges.map(({ edge, from }) => ({ moment, edge, from, distance: Math.abs(from + movedTicks - moment) })))
        .filter(({ moment, edge, distance }) => distance <= (this.isHeldOn(moment, edge) ? hold : reach))
        .sort((first, second) => first.distance - second.distance);
      for (const { moment, edge, from } of candidates) {
        const times = timesAfter(moment - from, true);
        if ((edge === "start" ? times.startTicks : times.endTicks) === moment) {
          if (this.landedAt !== moment) {
            this.click();
          }
          this.landedAt = moment;
          this.heldEdge = edge;
          return times;
        }
      }
    }
    this.landedAt = null;
    this.heldEdge = null;
    return timesAfter(movedTicks, false);
  }

  private isHeldOn(moment: number, edge: ClipEdge): boolean {
    return this.landedAt === moment && this.heldEdge === edge;
  }
}

function positionOf(clip: ClipView, edge: ClipEdge): number {
  return edge === "start" ? clip.startTicks : clip.startTicks + clip.durationTicks;
}
