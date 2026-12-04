// The trial's measurement protocol (docs/android.md, "Tauri app (trial)").
//
// For each of two preview sizes (the preview area in device pixels, then half of
// it): playback of a fixed number of frames at the clip's frame rate, then
// scrubbing to scattered times. Every frame records the engine's time (from the
// answer), the invoke's round trip, the bytes, the WebGL upload and draw, and
// when it was drawn; the summaries give the median, the 95th percentile, the
// maximum, the frame rate reached and the frames dropped.

import { TICKS_PER_SECOND, frameIndexAt, ticksOfFrame } from "$desktop/time/ticks";

import type { OpenedVideo } from "../api/mobileBackend";
import { decodeTimedPreviewFrame } from "../api/timedPreviewFrame";
import { playFrames, type PixelSize, type PlaybackRecord, type PlayerDependencies, type ShownFrame } from "../playback/framePlayer";
import { distributionOf, rounded, roundedDistribution, type Distribution } from "./statistics";

/** What a script (or the Measure button) asks for; every field is optional. */
export interface MeasurementRequest {
  /** The video's name in the trial folder (the open one, or the first, if left out). */
  video?: string;
  /** Slots played at each size. */
  playbackFrames?: number;
  /** Jumps at each size. */
  scrubJumps?: number;
  /** Requests waiting at the back end during playback. */
  framesAhead?: number;
  /** The report's file name, without `.json`. */
  reportName?: string;
  /** Words saying where the measurement ran ("emulator x86_64", "Pixel 9"). */
  label?: string;
}

export const DEFAULT_PLAYBACK_FRAMES = 150;
export const DEFAULT_SCRUB_JUMPS = 30;
export const DEFAULT_FRAMES_AHEAD = 2;
/** Version of the report's layout; change it when fields change meaning. */
export const REPORT_FORMAT_VERSION = 1;

/** The request a script wrote, checked. */
export function parseMeasurementRequest(text: string): MeasurementRequest {
  const parsed: unknown = JSON.parse(text);
  if (typeof parsed !== "object" || parsed === null || Array.isArray(parsed)) {
    throw new Error("a measurement request is a JSON object");
  }
  const fields = parsed as Record<string, unknown>;
  const request: MeasurementRequest = {};
  const readText = (name: "video" | "reportName" | "label") => {
    const value = fields[name];
    if (value !== undefined) {
      if (typeof value !== "string") {
        throw new Error(`${name} must be text`);
      }
      request[name] = value;
    }
  };
  const readCount = (name: "playbackFrames" | "scrubJumps" | "framesAhead", largest: number) => {
    const value = fields[name];
    if (value !== undefined) {
      if (typeof value !== "number" || !Number.isInteger(value) || value < 1 || value > largest) {
        throw new Error(`${name} must be a whole number from 1 to ${largest}`);
      }
      request[name] = value;
    }
  };
  readText("video");
  readText("reportName");
  readText("label");
  readCount("playbackFrames", 10_000);
  readCount("scrubJumps", 1_000);
  readCount("framesAhead", 8);
  return request;
}

/** Where the preview is drawn, as the measurement saw it. */
export interface PreviewArea {
  cssWidth: number;
  cssHeight: number;
  devicePixelRatio: number;
}

/** The two sizes measured: the preview area in device pixels, then half of it. */
export function measuredSizes(area: PreviewArea): { full: PixelSize; half: PixelSize } {
  const full = {
    width: Math.max(16, Math.round(area.cssWidth * area.devicePixelRatio)),
    height: Math.max(16, Math.round(area.cssHeight * area.devicePixelRatio)),
  };
  return {
    full,
    half: { width: Math.max(16, Math.round(full.width / 2)), height: Math.max(16, Math.round(full.height / 2)) },
  };
}

/**
 * `count` frame indices spread over `[0, frameCount)` in a fixed pseudo-random
 * order (the same on every run and every device), never twice the same in a row.
 */
export function scatteredFrameIndices(count: number, frameCount: number): number[] {
  // Mulberry32: a small, fixed generator; quality is plenty for picking times.
  let state = 0x2545f491;
  const nextFraction = () => {
    state = (state + 0x6d2b79f5) | 0;
    let mixed = Math.imul(state ^ (state >>> 15), 1 | state);
    mixed = (mixed + Math.imul(mixed ^ (mixed >>> 7), 61 | mixed)) ^ mixed;
    return ((mixed ^ (mixed >>> 14)) >>> 0) / 4_294_967_296;
  };
  const indices: number[] = [];
  for (let jump = 0; jump < count; jump += 1) {
    let index = Math.floor(nextFraction() * frameCount);
    if (frameCount > 1 && index === indices[indices.length - 1]) {
      index = (index + Math.floor(frameCount / 2)) % frameCount;
    }
    indices.push(index);
  }
  return indices;
}

/** One jump while scrubbing. Times in milliseconds. */
export interface ScrubJump {
  frameIndex: number;
  /** From asking for the frame to the animation frame it was drawn in. */
  latencyMilliseconds: number;
  roundTripMilliseconds: number;
  waitingMilliseconds: number;
  renderingMilliseconds: number;
  encodingMilliseconds: number;
  transferMilliseconds: number;
  bytes: number;
  decodeMilliseconds: number;
  drawMilliseconds: number;
  failure?: string;
}

/** Summary of a playback run. */
export interface PlaybackSummary {
  plannedFrames: number;
  shownFrames: number;
  skippedFrames: number;
  lateFrames: number;
  /** Skipped plus late: the slots that did not get their own frame in time. */
  droppedFrames: number;
  failedFrames: number;
  targetFramesPerSecond: number;
  /** Frames shown per second between the first and the last one. */
  achievedFramesPerSecond: number;
  /** From pressing play to the first frame drawn. */
  firstFrameMilliseconds: number;
  frameSize: PixelSize | null;
  engineRenderingMilliseconds: Distribution | null;
  engineWaitingMilliseconds: Distribution | null;
  engineEncodingMilliseconds: Distribution | null;
  roundTripMilliseconds: Distribution | null;
  transferMilliseconds: Distribution | null;
  bytes: Distribution | null;
  decodeMilliseconds: Distribution | null;
  drawMilliseconds: Distribution | null;
  intervalMilliseconds: Distribution | null;
}

/** Summary of a scrubbing run. */
export interface ScrubbingSummary {
  jumps: number;
  failedJumps: number;
  latencyMilliseconds: Distribution | null;
  roundTripMilliseconds: Distribution | null;
  engineRenderingMilliseconds: Distribution | null;
  transferMilliseconds: Distribution | null;
  drawMilliseconds: Distribution | null;
}

export interface PlaybackRun {
  kind: "playback";
  requestedSize: PixelSize;
  summary: PlaybackSummary;
  frames: ShownFrame[];
  skippedFrameIndices: number[];
  failures: Array<{ frameIndex: number; message: string }>;
}

export interface ScrubbingRun {
  kind: "scrubbing";
  requestedSize: PixelSize;
  summary: ScrubbingSummary;
  jumps: ScrubJump[];
}

/** The whole report, saved as JSON. */
export interface MeasurementReport {
  formatVersion: number;
  label: string;
  startedAt: string;
  finishedAt: string;
  request: MeasurementRequest;
  device: {
    userAgent: string;
    devicePixelRatio: number;
    screenCssWidth: number;
    screenCssHeight: number;
  };
  previewArea: PreviewArea;
  video: OpenedVideo & { durationSeconds: number; framesPerSecond: number };
  runs: Array<PlaybackRun | ScrubbingRun>;
}

/** What a measurement needs besides the player's dependencies. */
export interface MeasurementContext {
  video: OpenedVideo;
  request: MeasurementRequest;
  previewArea: PreviewArea;
  device: MeasurementReport["device"];
  /** Says what is being measured, for the screen. */
  onProgress: (message: string) => void;
  /** Wall-clock time, for the report. */
  currentDate: () => Date;
}

/** Runs the protocol and returns the report. */
export async function runMeasurement(
  context: MeasurementContext,
  dependencies: PlayerDependencies,
): Promise<MeasurementReport> {
  const { video, request } = context;
  const startedAt = context.currentDate().toISOString();
  const frameRate = video.frameRate;
  const totalFrames = Math.max(1, frameIndexAt(Math.max(0, video.durationTicks - 1), frameRate) + 1);
  const playbackFrames = Math.min(request.playbackFrames ?? DEFAULT_PLAYBACK_FRAMES, totalFrames);
  const scrubJumps = request.scrubJumps ?? DEFAULT_SCRUB_JUMPS;
  const framesAhead = request.framesAhead ?? DEFAULT_FRAMES_AHEAD;
  const sizes = measuredSizes(context.previewArea);
  const runs: Array<PlaybackRun | ScrubbingRun> = [];

  for (const [sizeName, size] of [
    ["preview area", sizes.full],
    ["half the preview area", sizes.half],
  ] as const) {
    context.onProgress(`Playback, ${sizeName} (${size.width} × ${size.height})…`);
    // One frame first, so the run starts with the decoders open.
    await dependencies.requestFrame(ticksOfFrame(0, frameRate), size);
    const record = await playFrames(
      { frameRate, firstFrameIndex: 0, frameCount: playbackFrames, size, framesAhead },
      dependencies,
    );
    runs.push(playbackRunOf(size, record));

    context.onProgress(`Scrubbing, ${sizeName} (${size.width} × ${size.height})…`);
    const jumps: ScrubJump[] = [];
    for (const frameIndex of scatteredFrameIndices(scrubJumps, totalFrames)) {
      jumps.push(await jumpTo(frameIndex, size, video, dependencies));
    }
    runs.push({ kind: "scrubbing", requestedSize: size, summary: scrubbingSummaryOf(jumps), jumps });
  }

  return {
    formatVersion: REPORT_FORMAT_VERSION,
    label: request.label ?? "",
    startedAt,
    finishedAt: context.currentDate().toISOString(),
    request,
    device: context.device,
    previewArea: context.previewArea,
    video: {
      ...video,
      durationSeconds: rounded(video.durationTicks / TICKS_PER_SECOND, 3),
      framesPerSecond: rounded(frameRate.numerator / frameRate.denominator, 3),
    },
    runs,
  };
}

/** Asks for one frame, draws it, and times the whole jump. */
async function jumpTo(
  frameIndex: number,
  size: PixelSize,
  video: OpenedVideo,
  dependencies: PlayerDependencies,
): Promise<ScrubJump> {
  const requestedAt = dependencies.now();
  try {
    const buffer = await dependencies.requestFrame(ticksOfFrame(frameIndex, video.frameRate), size);
    const receivedAt = dependencies.now();
    const decoded = decodeTimedPreviewFrame(buffer);
    const decodeMilliseconds = dependencies.now() - receivedAt;
    const paintTime = await dependencies.nextPaint();
    const drawStartedAt = dependencies.now();
    dependencies.drawFrame(decoded);
    const drawMilliseconds = dependencies.now() - drawStartedAt;
    const roundTripMilliseconds = receivedAt - requestedAt;
    const { waitingMilliseconds, renderingMilliseconds, encodingMilliseconds } = decoded.timings;
    return {
      frameIndex,
      latencyMilliseconds: Math.max(paintTime, drawStartedAt) - requestedAt,
      roundTripMilliseconds,
      waitingMilliseconds,
      renderingMilliseconds,
      encodingMilliseconds,
      transferMilliseconds: roundTripMilliseconds - waitingMilliseconds - renderingMilliseconds - encodingMilliseconds,
      bytes: decoded.byteLength,
      decodeMilliseconds,
      drawMilliseconds,
    };
  } catch (error) {
    return {
      frameIndex,
      latencyMilliseconds: Number.NaN,
      roundTripMilliseconds: Number.NaN,
      waitingMilliseconds: Number.NaN,
      renderingMilliseconds: Number.NaN,
      encodingMilliseconds: Number.NaN,
      transferMilliseconds: Number.NaN,
      bytes: Number.NaN,
      decodeMilliseconds: Number.NaN,
      drawMilliseconds: Number.NaN,
      failure: error instanceof Error ? error.message : JSON.stringify(error),
    };
  }
}

function playbackRunOf(size: PixelSize, record: PlaybackRecord): PlaybackRun {
  return {
    kind: "playback",
    requestedSize: size,
    summary: playbackSummaryOf(record),
    frames: record.shown,
    skippedFrameIndices: record.skippedFrameIndices,
    failures: record.failures,
  };
}

export function playbackSummaryOf(record: PlaybackRecord): PlaybackSummary {
  const shown = record.shown;
  const of = (pick: (frame: ShownFrame) => number) => roundedDistribution(distributionOf(shown.map(pick)));
  const intervals = shown.slice(1).map((frame, index) => frame.shownAt - (shown[index]?.shownAt ?? frame.shownAt));
  const first = shown[0];
  const last = shown[shown.length - 1];
  const showingTime = first && last ? last.shownAt - first.shownAt : 0;
  const lateFrames = shown.filter((frame) => frame.late).length;
  return {
    plannedFrames: record.plannedFrames,
    shownFrames: shown.length,
    skippedFrames: record.skippedFrameIndices.length,
    lateFrames,
    droppedFrames: record.skippedFrameIndices.length + lateFrames,
    failedFrames: record.failures.length,
    targetFramesPerSecond: rounded(1_000 / record.slotMilliseconds),
    achievedFramesPerSecond: showingTime > 0 ? rounded(((shown.length - 1) * 1_000) / showingTime) : 0,
    firstFrameMilliseconds: first ? rounded(first.shownAt - record.startedAt) : Number.NaN,
    frameSize: first ? { width: first.frameWidth, height: first.frameHeight } : null,
    engineRenderingMilliseconds: of((frame) => frame.renderingMilliseconds),
    engineWaitingMilliseconds: of((frame) => frame.waitingMilliseconds),
    engineEncodingMilliseconds: of((frame) => frame.encodingMilliseconds),
    roundTripMilliseconds: of((frame) => frame.roundTripMilliseconds),
    transferMilliseconds: of((frame) => frame.transferMilliseconds),
    bytes: of((frame) => frame.bytes),
    decodeMilliseconds: of((frame) => frame.decodeMilliseconds),
    drawMilliseconds: of((frame) => frame.drawMilliseconds),
    intervalMilliseconds: roundedDistribution(distributionOf(intervals)),
  };
}

export function scrubbingSummaryOf(jumps: ScrubJump[]): ScrubbingSummary {
  const of = (pick: (jump: ScrubJump) => number) => roundedDistribution(distributionOf(jumps.map(pick)));
  return {
    jumps: jumps.length,
    failedJumps: jumps.filter((jump) => jump.failure !== undefined).length,
    latencyMilliseconds: of((jump) => jump.latencyMilliseconds),
    roundTripMilliseconds: of((jump) => jump.roundTripMilliseconds),
    engineRenderingMilliseconds: of((jump) => jump.renderingMilliseconds),
    transferMilliseconds: of((jump) => jump.transferMilliseconds),
    drawMilliseconds: of((jump) => jump.drawMilliseconds),
  };
}

/** A few lines saying what was measured, for the system log and the screen. */
export function summaryLinesOf(report: MeasurementReport): string[] {
  const video = report.video;
  const lines = [
    `Kadr mobile trial${report.label ? ` (${report.label})` : ""}: ${video.name}, ` +
      `${video.widthInPixels}×${video.heightInPixels} at ${video.framesPerSecond} fps, ` +
      `renderer ${video.renderer}, decoding with ${video.mediaBackend}`,
  ];
  const describe = (name: string, distribution: Distribution | null) =>
    distribution ? `${name} ${distribution.p50}/${distribution.p95}/${distribution.max}` : `${name} -`;
  for (const run of report.runs) {
    const size = `${run.requestedSize.width}×${run.requestedSize.height}`;
    if (run.kind === "playback") {
      const summary = run.summary;
      lines.push(
        `playback ${size}: ${summary.achievedFramesPerSecond}/${summary.targetFramesPerSecond} fps, ` +
          `dropped ${summary.droppedFrames}/${summary.plannedFrames} (skipped ${summary.skippedFrames}, late ${summary.lateFrames}), ` +
          `ms p50/p95/max: ${describe("engine", summary.engineRenderingMilliseconds)}, ` +
          `${describe("round trip", summary.roundTripMilliseconds)}, ${describe("transfer", summary.transferMilliseconds)}, ` +
          `${describe("draw", summary.drawMilliseconds)}, ${describe("interval", summary.intervalMilliseconds)}`,
      );
    } else {
      const summary = run.summary;
      lines.push(
        `scrubbing ${size}: ${summary.jumps} jumps, ms p50/p95/max: ` +
          `${describe("latency", summary.latencyMilliseconds)}, ${describe("engine", summary.engineRenderingMilliseconds)}, ` +
          `${describe("transfer", summary.transferMilliseconds)}`,
      );
    }
  }
  return lines;
}

/** A report name from a date: `trial-2026-12-04T11-30-00`. */
export function reportNameFor(date: Date): string {
  return `trial-${date.toISOString().slice(0, 19).replace(/:/g, "-")}`;
}
