// The trial's measurement protocol (docs/android.md, "Tauri app (trial)").
//
// For each of two preview sizes (the preview area in device pixels, then half of
// it): playback of a fixed number of frames at the clip's frame rate, then
// scrubbing to scattered times. Every frame records the engine's time (from the
// answer), the invoke's round trip and its two legs, the bytes, the WebGL upload
// and draw until the GPU has done it, and when it was drawn; the summaries give
// the median, the 95th percentile, the maximum, the frame rate reached, the
// frames dropped, and the verdict of each pass criterion (`passCriteria.ts`).
// The preview reads the video's proxy unless the request turns proxies off.

import { TICKS_PER_SECOND, frameIndexAt, ticksOfFrame } from "$desktop/time/ticks";

import type { FrameTransport, OpenedVideo, ProxyStatus } from "../api/mobileBackend";
import { decodeTimedPreviewFrame } from "../api/timedPreviewFrame";
import {
  frameTripOf,
  playFrames,
  tauriCostOf,
  type FrameTrip,
  type PixelSize,
  type PlaybackRecord,
  type PlayerDependencies,
  type ShownFrame,
} from "../playback/framePlayer";
import { describeVerdict, verdictsAtSize, type SizeVerdict } from "./passCriteria";
import { distributionOf, rounded, roundedDistribution, type Distribution } from "./statistics";

/**
 * Whether the preview reads the video's proxy (decision 0046): `use`, or `off`
 * to measure the video itself. Either way the measurement waits until the
 * proxy is made, so making it never competes with the measurement.
 */
export type ProxyUse = "use" | "off";

/** What an app does: read the proxy. */
export const DEFAULT_PROXY_USE: ProxyUse = "use";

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
  /** How frames travel (`DEFAULT_FRAME_TRANSPORT`, the frame protocol, if left out). */
  transport?: FrameTransport;
  /** Whether the preview reads the video's proxy (`DEFAULT_PROXY_USE` if left out). */
  proxies?: ProxyUse;
  /** The report's file name, without `.json`. */
  reportName?: string;
  /** Words saying where the measurement ran ("emulator x86_64", "Pixel 9"). */
  label?: string;
}

export const DEFAULT_PLAYBACK_FRAMES = 150;
/**
 * Enough jumps that their p95 is not the second-worst one (nearest rank: the
 * 95th of 100), since a jump's latency moves in screen refreshes (16.7 ms at
 * 60 Hz).
 */
export const DEFAULT_SCRUB_JUMPS = 100;
export const DEFAULT_FRAMES_AHEAD = 2;
/**
 * Version of the report's layout; change it when fields change meaning. 2: the
 * draw time waits for the GPU, scrubbing latency runs to the frame displayed,
 * the trip's two legs, the cost Tauri adds, the verdicts and the startup times.
 * 3: each size's verdict also says whether playback and scrubbing passed apart
 * from Tauri's cost (`playbackAndScrubbingPassed`).
 * 4: the request says whether the preview read the video's proxy (`proxies`),
 * and the report what the proxy was (`proxy`).
 */
export const REPORT_FORMAT_VERSION = 4;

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
  const transport = fields.transport;
  if (transport !== undefined) {
    if (transport !== "invoke" && transport !== "protocol") {
      throw new Error('transport must be "invoke" or "protocol"');
    }
    request.transport = transport;
  }
  const proxies = fields.proxies;
  if (proxies !== undefined) {
    if (proxies !== "use" && proxies !== "off") {
      throw new Error('proxies must be "use" or "off"');
    }
    request.proxies = proxies;
  }
  readCount("playbackFrames", 10_000);
  readCount("scrubJumps", 1_000);
  readCount("framesAhead", 8);
  return request;
}

/**
 * The report name a request's text asks for, even when the rest of the request
 * is wrong (`null`: none, or not even JSON), so its failure can be reported
 * under the name a script waits for.
 */
export function reportNameIn(requestText: string): string | null {
  try {
    const parsed: unknown = JSON.parse(requestText);
    if (typeof parsed === "object" && parsed !== null && "reportName" in parsed) {
      const reportName = (parsed as { reportName: unknown }).reportName;
      return typeof reportName === "string" ? reportName : null;
    }
  } catch {
    // Not JSON: no name to report under.
  }
  return null;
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
export interface ScrubJump extends FrameTrip {
  frameIndex: number;
  /**
   * From asking for the frame to its display: the screen refresh after the
   * animation frame it was drawn in, or the GPU finishing it if that is later.
   */
  latencyMilliseconds: number;
  decodeMilliseconds: number;
  /** The WebGL calls queuing the upload and the draw. */
  drawCallMilliseconds: number;
  /** From the draw call to the GPU having drawn the frame (`NaN`: unknown). */
  uploadAndDrawMilliseconds: number;
  /** See `tauriCostOf` (`NaN` when the GPU's time is unknown). */
  tauriCostMilliseconds: number;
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
  /** Shown in their slot, the GPU done before the slot ended. */
  onTimeFrames: number;
  /** Frames whose GPU time is unknown (their lateness was judged by the animation frame alone). */
  gpuTimeUnknownFrames: number;
  slotMilliseconds: number;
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
  requestLegMilliseconds: Distribution | null;
  answerLegMilliseconds: Distribution | null;
  bytes: Distribution | null;
  decodeMilliseconds: Distribution | null;
  drawCallMilliseconds: Distribution | null;
  uploadAndDrawMilliseconds: Distribution | null;
  tauriCostMilliseconds: Distribution | null;
  intervalMilliseconds: Distribution | null;
}

/** Summary of a scrubbing run. */
export interface ScrubbingSummary {
  jumps: number;
  failedJumps: number;
  /** Jumps whose GPU time is unknown (their latency runs to the next screen refresh only). */
  gpuTimeUnknownJumps: number;
  latencyMilliseconds: Distribution | null;
  roundTripMilliseconds: Distribution | null;
  engineRenderingMilliseconds: Distribution | null;
  transferMilliseconds: Distribution | null;
  requestLegMilliseconds: Distribution | null;
  answerLegMilliseconds: Distribution | null;
  decodeMilliseconds: Distribution | null;
  drawCallMilliseconds: Distribution | null;
  uploadAndDrawMilliseconds: Distribution | null;
  tauriCostMilliseconds: Distribution | null;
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

/** When the page started and first showed a frame, on the device's clock. */
export interface StartupTimes {
  /** `performance.timeOrigin`: the web view starting to load the page, in milliseconds since the Unix epoch. */
  pageStartedAtEpochMilliseconds: number;
  /** The GPU having drawn the first frame the app showed (`null`: none yet), in milliseconds since the Unix epoch. */
  firstFrameDrawnAtEpochMilliseconds: number | null;
  /** The steps before it, in milliseconds since the page started (`null`: not reached). */
  videosListedMilliseconds: number | null;
  /** The back end having opened the video (its preview thread started first: media backend, renderer). */
  videoOpenedMilliseconds: number | null;
  /** The first frame's bytes in the web view. */
  firstFrameReceivedMilliseconds: number | null;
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
  /** The video's proxy (`null`: none asked for), used unless `request.proxies` is `off`. */
  proxy: ProxyStatus | null;
  /** For the cold start: a script compares them with the time it started the app. */
  startup: StartupTimes & { firstFrameSincePageStartMilliseconds: number | null };
  runs: Array<PlaybackRun | ScrubbingRun>;
  /** The pass criteria at each size; the preview area's own size decides. */
  verdicts: SizeVerdict[];
}

/** What a measurement needs besides the player's dependencies. */
export interface MeasurementContext {
  video: OpenedVideo;
  request: MeasurementRequest;
  /** The video's proxy, once made. */
  proxy: ProxyStatus | null;
  previewArea: PreviewArea;
  device: MeasurementReport["device"];
  /** Says what is being measured, for the screen. */
  onProgress: (message: string) => void;
  /** Wall-clock time, for the report. */
  currentDate: () => Date;
  /** The startup times, read when the report is written. */
  startupTimes: () => StartupTimes;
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
  const verdicts: SizeVerdict[] = [];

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
    const playback = playbackRunOf(size, record);
    runs.push(playback);

    context.onProgress(`Scrubbing, ${sizeName} (${size.width} × ${size.height})…`);
    const jumps: ScrubJump[] = [];
    for (const frameIndex of scatteredFrameIndices(scrubJumps, totalFrames)) {
      jumps.push(await jumpTo(frameIndex, size, video, dependencies));
    }
    const scrubbing = scrubbingSummaryOf(jumps);
    runs.push({ kind: "scrubbing", requestedSize: size, summary: scrubbing, jumps });
    verdicts.push(
      verdictsAtSize(sizeName, size, {
        plannedFrames: playback.summary.plannedFrames,
        onTimeFrames: playback.summary.onTimeFrames,
        slotMilliseconds: playback.summary.slotMilliseconds,
        frameInterval: playback.summary.intervalMilliseconds,
        playbackTauriCost: playback.summary.tauriCostMilliseconds,
        scrubbingLatency: scrubbing.latencyMilliseconds,
        scrubbingTauriCost: scrubbing.tauriCostMilliseconds,
      }),
    );
  }
  const startup = context.startupTimes();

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
    proxy: context.proxy,
    startup: {
      ...startup,
      firstFrameSincePageStartMilliseconds:
        startup.firstFrameDrawnAtEpochMilliseconds === null
          ? null
          : rounded(startup.firstFrameDrawnAtEpochMilliseconds - startup.pageStartedAtEpochMilliseconds),
    },
    runs,
    verdicts,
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
    await dependencies.nextPaint();
    const drawStartedAt = dependencies.now();
    const drawnByGpu = dependencies.drawFrame(decoded);
    const drawCallMilliseconds = dependencies.now() - drawStartedAt;
    // The frame reaches the screen with the next refresh at the earliest, and
    // not before the GPU has drawn it.
    const [drawnAt, nextPaintAt] = await Promise.all([drawnByGpu, dependencies.nextPaint()]);
    const displayedAt = Math.max(nextPaintAt, drawStartedAt, Number.isFinite(drawnAt) ? drawnAt : 0);
    const trip = frameTripOf(decoded, requestedAt, receivedAt, dependencies.clockOriginEpochMilliseconds);
    const uploadAndDrawMilliseconds = drawnAt - drawStartedAt;
    return {
      ...trip,
      frameIndex,
      latencyMilliseconds: displayedAt - requestedAt,
      decodeMilliseconds,
      drawCallMilliseconds,
      uploadAndDrawMilliseconds,
      tauriCostMilliseconds: tauriCostOf(trip, decodeMilliseconds, uploadAndDrawMilliseconds),
    };
  } catch (error) {
    return {
      frameIndex,
      latencyMilliseconds: Number.NaN,
      roundTripMilliseconds: Number.NaN,
      waitingMilliseconds: Number.NaN,
      renderingMilliseconds: Number.NaN,
      encodingMilliseconds: Number.NaN,
      requestLegMilliseconds: Number.NaN,
      answerLegMilliseconds: Number.NaN,
      transferMilliseconds: Number.NaN,
      bytes: Number.NaN,
      decodeMilliseconds: Number.NaN,
      drawCallMilliseconds: Number.NaN,
      uploadAndDrawMilliseconds: Number.NaN,
      tauriCostMilliseconds: Number.NaN,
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
    onTimeFrames: shown.length - lateFrames,
    gpuTimeUnknownFrames: shown.filter((frame) => !Number.isFinite(frame.drawnByGpuAt)).length,
    slotMilliseconds: rounded(record.slotMilliseconds, 3),
    targetFramesPerSecond: rounded(1_000 / record.slotMilliseconds),
    achievedFramesPerSecond: showingTime > 0 ? rounded(((shown.length - 1) * 1_000) / showingTime) : 0,
    firstFrameMilliseconds: first ? rounded(first.shownAt - record.startedAt) : Number.NaN,
    frameSize: first ? { width: first.frameWidth, height: first.frameHeight } : null,
    engineRenderingMilliseconds: of((frame) => frame.renderingMilliseconds),
    engineWaitingMilliseconds: of((frame) => frame.waitingMilliseconds),
    engineEncodingMilliseconds: of((frame) => frame.encodingMilliseconds),
    roundTripMilliseconds: of((frame) => frame.roundTripMilliseconds),
    transferMilliseconds: of((frame) => frame.transferMilliseconds),
    requestLegMilliseconds: of((frame) => frame.requestLegMilliseconds),
    answerLegMilliseconds: of((frame) => frame.answerLegMilliseconds),
    bytes: of((frame) => frame.bytes),
    decodeMilliseconds: of((frame) => frame.decodeMilliseconds),
    drawCallMilliseconds: of((frame) => frame.drawCallMilliseconds),
    uploadAndDrawMilliseconds: of((frame) => frame.uploadAndDrawMilliseconds),
    tauriCostMilliseconds: of((frame) => frame.tauriCostMilliseconds),
    intervalMilliseconds: roundedDistribution(distributionOf(intervals)),
  };
}

export function scrubbingSummaryOf(jumps: ScrubJump[]): ScrubbingSummary {
  const of = (pick: (jump: ScrubJump) => number) => roundedDistribution(distributionOf(jumps.map(pick)));
  const succeeded = jumps.filter((jump) => jump.failure === undefined);
  return {
    jumps: jumps.length,
    failedJumps: jumps.length - succeeded.length,
    gpuTimeUnknownJumps: succeeded.filter((jump) => !Number.isFinite(jump.uploadAndDrawMilliseconds)).length,
    latencyMilliseconds: of((jump) => jump.latencyMilliseconds),
    roundTripMilliseconds: of((jump) => jump.roundTripMilliseconds),
    engineRenderingMilliseconds: of((jump) => jump.renderingMilliseconds),
    transferMilliseconds: of((jump) => jump.transferMilliseconds),
    requestLegMilliseconds: of((jump) => jump.requestLegMilliseconds),
    answerLegMilliseconds: of((jump) => jump.answerLegMilliseconds),
    decodeMilliseconds: of((jump) => jump.decodeMilliseconds),
    drawCallMilliseconds: of((jump) => jump.drawCallMilliseconds),
    uploadAndDrawMilliseconds: of((jump) => jump.uploadAndDrawMilliseconds),
    tauriCostMilliseconds: of((jump) => jump.tauriCostMilliseconds),
  };
}

/** A few lines saying what was measured, for the system log and the screen. */
export function summaryLinesOf(report: MeasurementReport): string[] {
  const video = report.video;
  const lines = [
    `Kadr mobile trial${report.label ? ` (${report.label})` : ""}: ${video.name}, ` +
      `${video.widthInPixels}×${video.heightInPixels} at ${video.framesPerSecond} fps, ` +
      `renderer ${video.renderer}, decoding with ${video.mediaBackend}, ${describeProxyUse(report.request, report.proxy)}`,
  ];
  const describe = (name: string, distribution: Distribution | null) =>
    distribution ? `${name} ${distribution.p50}/${distribution.p95}/${distribution.max}` : `${name} -`;
  for (const run of report.runs) {
    const size = `${run.requestedSize.width}×${run.requestedSize.height}`;
    if (run.kind === "playback") {
      const summary = run.summary;
      lines.push(
        `playback ${size}: ${summary.achievedFramesPerSecond}/${summary.targetFramesPerSecond} fps, ` +
          `on time ${summary.onTimeFrames}/${summary.plannedFrames}, ` +
          `dropped ${summary.droppedFrames} (skipped ${summary.skippedFrames}, late ${summary.lateFrames}), ` +
          `ms p50/p95/max: ${describe("engine", summary.engineRenderingMilliseconds)}, ` +
          `${describe("round trip", summary.roundTripMilliseconds)}, ${describe("transfer", summary.transferMilliseconds)}, ` +
          `${describe("upload+draw", summary.uploadAndDrawMilliseconds)}, ${describe("Tauri cost", summary.tauriCostMilliseconds)}, ` +
          `${describe("interval", summary.intervalMilliseconds)}`,
      );
    } else {
      const summary = run.summary;
      lines.push(
        `scrubbing ${size}: ${summary.jumps} jumps, ms p50/p95/max: ` +
          `${describe("latency", summary.latencyMilliseconds)}, ${describe("engine", summary.engineRenderingMilliseconds)}, ` +
          `${describe("transfer", summary.transferMilliseconds)}, ${describe("Tauri cost", summary.tauriCostMilliseconds)}`,
      );
    }
  }
  for (const verdict of report.verdicts) {
    const failed = verdict.criteria.filter((criterion) => criterion.passed !== true).map((criterion) => criterion.criterion);
    lines.push(
      `verdict at ${verdict.sizeName} (${verdict.size.width}×${verdict.size.height}): ${describeVerdict(verdict.passed)}` +
        `, playback and scrubbing ${describeVerdict(verdict.playbackAndScrubbingPassed)}` +
        (failed.length > 0 ? ` (not met: ${failed.join("; ")})` : ""),
    );
  }
  return lines;
}

/** What the preview read: the video's proxy, or the video itself and why. */
export function describeProxyUse(request: MeasurementRequest, proxy: ProxyStatus | null): string {
  if ((request.proxies ?? DEFAULT_PROXY_USE) === "off") {
    return "proxies off";
  }
  switch (proxy?.state) {
    case "ready":
      return `from its ${proxy.widthInPixels}×${proxy.heightInPixels} proxy`;
    case "notNeeded":
      return "no proxy needed";
    case "failed":
      return `no proxy (${proxy.message})`;
    default:
      return "no proxy";
  }
}

/** A report name from a date: `trial-2026-12-04T11-30-00`. */
export function reportNameFor(date: Date): string {
  return `trial-${date.toISOString().slice(0, 19).replace(/:/g, "-")}`;
}
