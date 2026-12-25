// The guides that tell when what a finger or the mouse moves on the preview is well
// placed (decision records 0147 and 0159): in the middle of the picture, against one of its
// edges, or in line with another title or clip shown at the same moment. Close
// to such a place, what is moved lands on it exactly. Everything is in canvas
// pixels, and pure, so it is tested without a screen.

import { applyMatrix, type AffineMatrix, type Point } from "../blur/sourceMapping";

/** The upright rectangle around a picture on the canvas. */
export interface Bounds {
  left: number;
  top: number;
  right: number;
  bottom: number;
}

/** A line to draw: upright at x = `at`, or level at y = `at`, from `from` to `to` along the other axis. */
export interface AlignmentGuide {
  direction: "upright" | "level";
  at: number;
  from: number;
  to: number;
}

/** Which lines of the moved picture may land on a guide: its edges make sense only when it is not turned nor resized. */
export type MovedLines = "all" | "middle";

/** How far to move to be aligned, and the guides it is then on. */
export interface Alignment {
  moved: Point;
  guides: AlignmentGuide[];
}

/** Two lines closer than this are the same line (positions are floats). */
const SAME_LINE = 0.5;

/** One axis of a rectangle: from `start` to `end`. */
interface Span {
  start: number;
  end: number;
}

/** A place one line of the moved picture may land on. */
interface Candidate {
  /** Where the moved picture's line is now, and where it would land. */
  line: number;
  at: number;
  /** What the guide runs along, on the other axis. */
  across: Span;
  /** The canvas's own edge: not worth a line when the picture is centred too. */
  isCanvasEdge: boolean;
}

/** The rectangle around the `width` × `height` picture drawn with `matrix`. */
export function boundsOf(matrix: AffineMatrix, width: number, height: number): Bounds {
  const corners = [
    { x: 0, y: 0 },
    { x: width, y: 0 },
    { x: width, y: height },
    { x: 0, y: height },
  ].map((corner) => applyMatrix(matrix, corner));
  const across = corners.map((corner) => corner.x);
  const down = corners.map((corner) => corner.y);
  return { left: Math.min(...across), top: Math.min(...down), right: Math.max(...across), bottom: Math.max(...down) };
}

/**
 * How the picture around `moving` lines up with the canvas and with
 * `neighbours`, for lines less than `reach` away on each axis: the closest one
 * on each axis wins, and every line it is then on gets its guide.
 */
export function alignmentOf(
  moving: Bounds,
  canvas: { width: number; height: number },
  neighbours: Bounds[],
  reach: Point,
  lines: MovedLines,
): Alignment {
  const x = alignedOnAxis(
    { start: moving.left, end: moving.right },
    { start: moving.top, end: moving.bottom },
    { start: 0, end: canvas.width },
    { start: 0, end: canvas.height },
    neighbours.map((box) => ({ along: { start: box.left, end: box.right }, across: { start: box.top, end: box.bottom } })),
    reach.x,
    lines,
  );
  const y = alignedOnAxis(
    { start: moving.top, end: moving.bottom },
    { start: moving.left, end: moving.right },
    { start: 0, end: canvas.height },
    { start: 0, end: canvas.width },
    neighbours.map((box) => ({ along: { start: box.top, end: box.bottom }, across: { start: box.left, end: box.right } })),
    reach.y,
    lines,
  );
  return {
    moved: { x: x.moved, y: y.moved },
    guides: [
      ...x.lines.map((line) => ({ direction: "upright" as const, ...line })),
      ...y.lines.map((line) => ({ direction: "level" as const, ...line })),
    ],
  };
}

/** The guides as short names, to tell a new one from one the finger is already on. */
export function guideNames(guides: AlignmentGuide[]): string[] {
  return guides.map((guide) => `${guide.direction} ${Math.round(guide.at)}`);
}

function alignedOnAxis(
  moving: Span,
  movingAcross: Span,
  canvas: Span,
  canvasAcross: Span,
  neighbours: Array<{ along: Span; across: Span }>,
  reach: number,
  lines: MovedLines,
): { moved: number; lines: Array<{ at: number; from: number; to: number }> } {
  const candidates: Candidate[] = [
    { line: middleOf(moving), at: middleOf(canvas), across: canvasAcross, isCanvasEdge: false },
  ];
  if (lines === "all") {
    candidates.push(
      { line: moving.start, at: canvas.start, across: canvasAcross, isCanvasEdge: true },
      { line: moving.end, at: canvas.end, across: canvasAcross, isCanvasEdge: true },
    );
  }
  for (const { along, across } of neighbours) {
    const joined = { start: Math.min(across.start, movingAcross.start), end: Math.max(across.end, movingAcross.end) };
    const add = (line: number, at: number): number => candidates.push({ line, at, across: joined, isCanvasEdge: false });
    add(middleOf(moving), middleOf(along));
    if (lines === "all") {
      add(moving.start, along.start);
      add(moving.end, along.end);
      add(moving.start, along.end);
      add(moving.end, along.start);
    }
  }

  // The first of the closest: the canvas's middle comes before the rest.
  let moved: number | null = null;
  for (const candidate of candidates) {
    const distance = candidate.at - candidate.line;
    if (Math.abs(distance) <= reach && (moved === null || Math.abs(distance) < Math.abs(moved) - SAME_LINE)) {
      moved = distance;
    }
  }
  if (moved === null) {
    return { moved: 0, lines: [] };
  }

  const landed = candidates.filter((candidate) => Math.abs(candidate.line + (moved ?? 0) - candidate.at) < SAME_LINE);
  const isCentred = landed.some((candidate) => candidate.at === middleOf(canvas));
  const drawn: Array<{ at: number; from: number; to: number }> = [];
  for (const candidate of landed) {
    const isOnCanvasEdge = [canvas.start, canvas.end].some((edge) => Math.abs(candidate.at - edge) < SAME_LINE);
    if (isCentred && (candidate.isCanvasEdge || isOnCanvasEdge)) {
      continue;
    }
    const same = drawn.find((line) => Math.abs(line.at - candidate.at) < SAME_LINE);
    if (same) {
      same.from = Math.min(same.from, candidate.across.start);
      same.to = Math.max(same.to, candidate.across.end);
    } else {
      drawn.push({ at: candidate.at, from: candidate.across.start, to: candidate.across.end });
    }
  }
  return { moved, lines: drawn };
}

function middleOf(span: Span): number {
  return (span.start + span.end) / 2;
}
