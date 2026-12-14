// Playing preview frames at the clip's frame rate, as the app's Play button and
// the measurement both do.
//
// Time is cut into slots of 1 / fps. The first frame shown starts the clock,
// unless an outside clock says when the first slot starts (the editor's sound,
// decision record 0049: each frame is shown when its sound is heard); every
// frame is drawn in the first animation frame of its slot, never earlier. A frame is **late** when it is drawn in an animation frame after its
// slot has ended, or when the GPU finishes drawing it after its slot has ended
// (WebGL calls return before the GPU has done the work: such a frame would
// reach the screen together with the next one, or after it). The player keeps
// `framesAhead` requests waiting at the back end, so the engine works on the
// next frames while the web view receives and draws this one; a frame whose
// slot is already over when its turn to be asked comes is **skipped**, so
// playback stays in time instead of slowing down. The editor also skips a
// frame whose answer is expected after its slot has begun
// (`skipsFramesExpectedLate`, from the last round trips): on a device too slow
// for every frame, the frames it does show then come on time, with their
// sound, instead of each arriving a round trip late. Late and skipped frames
// are the dropped frames.

import { ticksOfFrame, type FrameRate } from "$desktop/time/ticks";

import { decodeTimedPreviewFrame, type TimedPreviewFrame } from "../api/timedPreviewFrame";

/** A size in device pixels. */
export interface PixelSize {
  width: number;
  height: number;
}

/** What the player needs from the app (and tests give it instead). */
export interface PlayerDependencies {
  /** Asks the back end for the frame at `timeTicks`, fitting `size`. */
  requestFrame(timeTicks: number, size: PixelSize): Promise<ArrayBuffer>;
  /**
   * Draws a frame on the screen (WebGL: queues the planes' upload and the
   * draw), and resolves with `now()` once the GPU has done it, or `NaN` when
   * that cannot be known.
   */
  drawFrame(frame: TimedPreviewFrame): Promise<number>;
  /** A monotonic clock in milliseconds (`performance.now`). */
  now(): number;
  /**
   * When `now()` was 0, in milliseconds since the Unix epoch on the device's
   * clock (`performance.timeOrigin`): the back end's arrival times use it.
   */
  clockOriginEpochMilliseconds: number;
  /** Resolves in the next animation frame with its time (`requestAnimationFrame`). */
  nextPaint(): Promise<number>;
}

/** What to play. */
export interface PlaybackPlan {
  frameRate: FrameRate;
  /** The clip's frame to start at. */
  firstFrameIndex: number;
  /** How many slots to play. */
  frameCount: number;
  /** The size frames are asked at. */
  size: PixelSize;
  /** Requests waiting at the back end at most (1: ask the next frame only once this one is back). */
  framesAhead: number;
  /** Asked before every frame: `true` stops playback (pause). */
  shouldStop?: () => boolean;
  /**
   * When the first slot starts on `now()`'s clock, from an outside clock (the
   * sound), asked again before every decision so the slots follow it;
   * `undefined` while it does not know. Without it, or until it knows, the
   * first frame drawn starts the clock.
   */
  slotZeroStartsAt?: () => number | undefined;
  /**
   * Skip a frame when its answer is expected after its slot has begun (the
   * median of the last round trips: arriving later, it would be drawn after
   * its slot), not only once its slot is over. The editor's playback does; the
   * measurements do not, so they stay comparable.
   */
  skipsFramesExpectedLate?: boolean;
  /** Called after each frame is drawn. */
  onFrameShown?: (frameIndex: number, timeTicks: number) => void;
}

/** One frame's trip from the request to its bytes in the web view. Times are in milliseconds. */
export interface FrameTrip {
  /** From asking the back end to having the bytes in the web view. */
  roundTripMilliseconds: number;
  /** The engine's own times, from the answer. */
  waitingMilliseconds: number;
  renderingMilliseconds: number;
  encodingMilliseconds: number;
  /** From asking to the back end receiving the request (the device's clock on both sides). */
  requestLegMilliseconds: number;
  /** From the answer being written to its bytes in the web view. */
  answerLegMilliseconds: number;
  /** What the round trip spent outside the engine (both legs): Tauri's IPC and the web view. */
  transferMilliseconds: number;
  bytes: number;
}

/** The trip of `frame`, asked at `requestedAt` and received at `receivedAt` (`now()` times). */
export function frameTripOf(
  frame: TimedPreviewFrame,
  requestedAt: number,
  receivedAt: number,
  clockOriginEpochMilliseconds: number,
): FrameTrip {
  const { waitingMilliseconds, renderingMilliseconds, encodingMilliseconds, receivedAtEpochMilliseconds } = frame.timings;
  const roundTripMilliseconds = receivedAt - requestedAt;
  const transferMilliseconds = roundTripMilliseconds - waitingMilliseconds - renderingMilliseconds - encodingMilliseconds;
  const requestLegMilliseconds = receivedAtEpochMilliseconds - (clockOriginEpochMilliseconds + requestedAt);
  return {
    roundTripMilliseconds,
    waitingMilliseconds,
    renderingMilliseconds,
    encodingMilliseconds,
    requestLegMilliseconds,
    answerLegMilliseconds: transferMilliseconds - requestLegMilliseconds,
    transferMilliseconds,
    bytes: frame.byteLength,
  };
}

/**
 * What showing a frame costs because the interface is a web view, in
 * milliseconds: the round trip minus the engine's waiting and rendering (so
 * both legs of the IPC and writing the answer), plus reading the answer and
 * the GPU's upload and draw.
 */
export function tauriCostOf(trip: FrameTrip, decodeMilliseconds: number, uploadAndDrawMilliseconds: number): number {
  return trip.roundTripMilliseconds - trip.waitingMilliseconds - trip.renderingMilliseconds + decodeMilliseconds + uploadAndDrawMilliseconds;
}

/** One frame drawn during playback. Times are in milliseconds. */
export interface ShownFrame extends FrameTrip {
  /** Its slot, counted from the first frame of the plan. */
  slot: number;
  frameIndex: number;
  timeTicks: number;
  frameWidth: number;
  frameHeight: number;
  /** Reading the answer's header and planes. */
  decodeMilliseconds: number;
  /** The WebGL calls queuing the upload and the draw (they return before the GPU does it). */
  drawCallMilliseconds: number;
  /** From the draw call to the GPU having uploaded the planes and drawn the frame (`NaN`: unknown). */
  uploadAndDrawMilliseconds: number;
  /** See {@link tauriCostOf} (`NaN` when the GPU's time is unknown). */
  tauriCostMilliseconds: number;
  /** The time of the animation frame the frame was drawn in. */
  shownAt: number;
  /** When the GPU had drawn it (`NaN`: unknown). */
  drawnByGpuAt: number;
  /** Drawn, or finished by the GPU, after its slot had ended. */
  late: boolean;
}

/** What happened during playback. */
export interface PlaybackRecord {
  plannedFrames: number;
  slotMilliseconds: number;
  /** When playback was asked to start. */
  startedAt: number;
  shown: ShownFrame[];
  /** Frames never asked for: their slot was over when their turn came. */
  skippedFrameIndices: number[];
  /** Frames the back end could not make. */
  failures: Array<{ frameIndex: number; message: string }>;
  /** Whether `shouldStop` ended playback early. */
  stopped: boolean;
}

/** Frames drawn this close before their slot count as on time (screen refreshes jitter). */
const LARGEST_PRESENTATION_TOLERANCE_MILLISECONDS = 4;
/** How many of the last round trips predict when the next answer comes. */
const PREDICTING_ROUND_TRIPS = 5;

/** The median of `values` (0 for none). */
function medianOf(values: readonly number[]): number {
  if (values.length === 0) {
    return 0;
  }
  const sorted = [...values].sort((first, second) => first - second);
  return sorted[Math.floor(sorted.length / 2)] ?? 0;
}

interface AskedFrame {
  slot: number;
  frameIndex: number;
  timeTicks: number;
  requestedAt: number;
  answer: Promise<Answer>;
}

type Answer =
  | { succeeded: true; buffer: ArrayBuffer; receivedAt: number }
  | { succeeded: false; message: string; receivedAt: number };

/** Plays `plan` and records every frame. */
export async function playFrames(plan: PlaybackPlan, dependencies: PlayerDependencies): Promise<PlaybackRecord> {
  const slotMilliseconds = (1_000 * plan.frameRate.denominator) / plan.frameRate.numerator;
  const tolerance = Math.min(LARGEST_PRESENTATION_TOLERANCE_MILLISECONDS, slotMilliseconds / 4);
  const record: PlaybackRecord = {
    plannedFrames: plan.frameCount,
    slotMilliseconds,
    startedAt: dependencies.now(),
    shown: [],
    skippedFrameIndices: [],
    failures: [],
    stopped: false,
  };
  const isStopRequested = () => plan.shouldStop?.() ?? false;
  /** When slot 0 starts, once the first frame is drawn. */
  let clockStart: number | undefined;
  const slotEnd = (slot: number) => (clockStart ?? Number.POSITIVE_INFINITY) + (slot + 1) * slotMilliseconds;
  const slotStart = (slot: number) => (clockStart ?? Number.NEGATIVE_INFINITY) + slot * slotMilliseconds;

  /** Follows the outside clock, if any: it moves the slots, never the other way round. */
  const followOutsideClock = () => {
    const outside = plan.slotZeroStartsAt?.();
    if (outside !== undefined && Number.isFinite(outside)) {
      clockStart = outside;
    }
  };

  const waiting: AskedFrame[] = [];
  const gpuAnswers: Array<Promise<void>> = [];
  /** The last round trips, from asking to the answer (milliseconds). */
  const roundTrips: number[] = [];
  /**
   * Whether the answer for `slot`, asked now, is expected after the slot has
   * begun (never before the clock has started: no slot has a start yet).
   */
  const isExpectedLate = (slot: number) =>
    plan.skipsFramesExpectedLate === true &&
    clockStart !== undefined &&
    roundTrips.length > 0 &&
    dependencies.now() + medianOf(roundTrips) > slotStart(slot);
  let nextSlot = 0;
  // Once playback is stopped, nothing more is asked: the back end answers every
  // request in order, so a frame asked now would delay the seek that follows.
  const askAhead = () => {
    followOutsideClock();
    while (!isStopRequested() && waiting.length < plan.framesAhead && nextSlot < plan.frameCount) {
      const slot = nextSlot;
      nextSlot += 1;
      const frameIndex = plan.firstFrameIndex + slot;
      if (dependencies.now() > slotEnd(slot) - tolerance || isExpectedLate(slot)) {
        record.skippedFrameIndices.push(frameIndex);
        continue;
      }
      const timeTicks = ticksOfFrame(frameIndex, plan.frameRate);
      waiting.push({
        slot,
        frameIndex,
        timeTicks,
        requestedAt: dependencies.now(),
        answer: dependencies.requestFrame(timeTicks, plan.size).then(
          (buffer): Answer => ({ succeeded: true, buffer, receivedAt: dependencies.now() }),
          (error: unknown): Answer => ({ succeeded: false, message: messageOf(error), receivedAt: dependencies.now() }),
        ),
      });
    }
  };

  askAhead();
  while (waiting.length > 0) {
    if (isStopRequested()) {
      record.stopped = true;
      break;
    }
    const asked = waiting.shift();
    if (!asked) {
      break;
    }
    const answer = await asked.answer;
    roundTrips.push(answer.receivedAt - asked.requestedAt);
    if (roundTrips.length > PREDICTING_ROUND_TRIPS) {
      roundTrips.shift();
    }
    askAhead();
    if (!answer.succeeded) {
      record.failures.push({ frameIndex: asked.frameIndex, message: answer.message });
      continue;
    }
    const decodeStartedAt = dependencies.now();
    const decoded = decodeTimedPreviewFrame(answer.buffer);
    const decodeMilliseconds = dependencies.now() - decodeStartedAt;

    let paintTime = await dependencies.nextPaint();
    followOutsideClock();
    while (paintTime < slotStart(asked.slot) - tolerance && !isStopRequested()) {
      paintTime = await dependencies.nextPaint();
      followOutsideClock();
    }
    if (isStopRequested()) {
      record.stopped = true;
      break;
    }
    const drawStartedAt = dependencies.now();
    const drawnByGpu = dependencies.drawFrame(decoded);
    const drawCallMilliseconds = dependencies.now() - drawStartedAt;
    clockStart ??= paintTime - asked.slot * slotMilliseconds;
    const slotEndsAt = slotEnd(asked.slot);
    const trip = frameTripOf(decoded, asked.requestedAt, answer.receivedAt, dependencies.clockOriginEpochMilliseconds);
    const shown: ShownFrame = {
      ...trip,
      slot: asked.slot,
      frameIndex: asked.frameIndex,
      timeTicks: asked.timeTicks,
      frameWidth: decoded.frame.width,
      frameHeight: decoded.frame.height,
      decodeMilliseconds,
      drawCallMilliseconds,
      uploadAndDrawMilliseconds: Number.NaN,
      tauriCostMilliseconds: Number.NaN,
      shownAt: paintTime,
      drawnByGpuAt: Number.NaN,
      late: paintTime >= slotEndsAt - tolerance,
    };
    record.shown.push(shown);
    // The GPU's answer comes later: playback goes on meanwhile.
    gpuAnswers.push(
      drawnByGpu.then((drawnAt) => {
        shown.drawnByGpuAt = drawnAt;
        shown.uploadAndDrawMilliseconds = drawnAt - drawStartedAt;
        shown.tauriCostMilliseconds = tauriCostOf(trip, decodeMilliseconds, shown.uploadAndDrawMilliseconds);
        if (drawnAt > slotEndsAt) {
          shown.late = true;
        }
      }),
    );
    plan.onFrameShown?.(asked.frameIndex, asked.timeTicks);
    askAhead();
  }
  await Promise.all(gpuAnswers);
  return record;
}

function messageOf(error: unknown): string {
  if (typeof error === "object" && error !== null && "details" in error) {
    return String((error as { details: unknown }).details);
  }
  return error instanceof Error ? error.message : String(error);
}
