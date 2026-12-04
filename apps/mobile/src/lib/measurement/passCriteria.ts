// The trial's pass criteria, set before measuring (docs/android.md, "Tauri app
// (trial)", "Pass criteria"). Each preview size gets a verdict; the one that
// decides is the preview area's own size.

import type { PixelSize } from "../playback/framePlayer";
import type { Distribution } from "./statistics";

/** The limits. */
export const PASS_CRITERIA = {
  /** Playback is smooth when at least this share of its frames are shown in their slot... */
  smallestShareOfFramesOnTime: 0.95,
  /**
   * ...and 95 % of the intervals between frames shown are at most this many
   * slots: 40 ms at 30 fps.
   */
  longestFrameIntervalP95InSlots: 1.2,
  /** Scrubbing is smooth when 95 % of jumps show their frame within this time of the request. */
  longestScrubbingLatencyP95Milliseconds: 150,
  /** What the web view adds to a frame (see `tauriCostOf`) is small enough when its p95 is at most this. */
  largestTauriCostP95Milliseconds: 10,
} as const;

/** One criterion, measured. */
export interface CriterionVerdict {
  criterion: string;
  /** The measured value (`null`: nothing to measure, for example no frame shown). */
  measured: number | null;
  limit: number;
  /** Whether the measured value must be at least or at most the limit. */
  comparison: "atLeast" | "atMost";
  /** `null` when nothing was measured. */
  passed: boolean | null;
}

/** The verdicts at one preview size. */
export interface SizeVerdict {
  sizeName: string;
  size: PixelSize;
  criteria: CriterionVerdict[];
  /** Every criterion passed (`null`: one could not be measured). */
  passed: boolean | null;
}

/** What the verdicts read from a size's playback and scrubbing summaries. */
export interface MeasuredAtOneSize {
  plannedFrames: number;
  onTimeFrames: number;
  slotMilliseconds: number;
  frameInterval: Distribution | null;
  playbackTauriCost: Distribution | null;
  scrubbingLatency: Distribution | null;
  scrubbingTauriCost: Distribution | null;
}

function verdictOf(
  criterion: string,
  measured: number | null | undefined,
  limit: number,
  comparison: "atLeast" | "atMost",
): CriterionVerdict {
  const value = measured === undefined || measured === null || !Number.isFinite(measured) ? null : measured;
  const passed = value === null ? null : comparison === "atLeast" ? value >= limit : value <= limit;
  return { criterion, measured: value, limit, comparison, passed };
}

/** The verdicts of one size. */
export function verdictsAtSize(sizeName: string, size: PixelSize, measured: MeasuredAtOneSize): SizeVerdict {
  const share = measured.plannedFrames > 0 ? measured.onTimeFrames / measured.plannedFrames : null;
  const longestInterval =
    Math.round(PASS_CRITERIA.longestFrameIntervalP95InSlots * measured.slotMilliseconds * 10) / 10;
  const criteria = [
    verdictOf("playback: share of frames shown in their slot", share, PASS_CRITERIA.smallestShareOfFramesOnTime, "atLeast"),
    verdictOf("playback: p95 interval between frames (ms)", measured.frameInterval?.p95, longestInterval, "atMost"),
    verdictOf(
      "scrubbing: p95 request to displayed (ms)",
      measured.scrubbingLatency?.p95,
      PASS_CRITERIA.longestScrubbingLatencyP95Milliseconds,
      "atMost",
    ),
    verdictOf(
      "playback: p95 cost Tauri adds (ms)",
      measured.playbackTauriCost?.p95,
      PASS_CRITERIA.largestTauriCostP95Milliseconds,
      "atMost",
    ),
    verdictOf(
      "scrubbing: p95 cost Tauri adds (ms)",
      measured.scrubbingTauriCost?.p95,
      PASS_CRITERIA.largestTauriCostP95Milliseconds,
      "atMost",
    ),
  ];
  const passed = criteria.some((verdict) => verdict.passed === null)
    ? null
    : criteria.every((verdict) => verdict.passed === true);
  return { sizeName, size, criteria, passed };
}

/** "passed", "FAILED" or "unknown". */
export function describeVerdict(passed: boolean | null): string {
  return passed === null ? "unknown" : passed ? "passed" : "FAILED";
}
