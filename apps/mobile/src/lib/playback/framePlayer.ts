// Playing preview frames at the clip's frame rate, as the app's Play button and
// the measurement both do.
//
// Time is cut into slots of 1 / fps. The first frame shown starts the clock;
// every later frame is drawn in the first animation frame of its slot, never
// earlier. A frame drawn after its slot has ended is **late**. The player keeps
// `framesAhead` requests waiting at the back end, so the engine works on the
// next frames while the web view receives and draws this one; a frame whose
// slot is already over when its turn to be asked comes is **skipped**, so
// playback stays in time instead of slowing down. Late and skipped frames are
// the dropped frames.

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
  /** Draws a frame on the screen (WebGL: uploads the planes, draws). */
  drawFrame(frame: TimedPreviewFrame): void;
  /** A monotonic clock in milliseconds (`performance.now`). */
  now(): number;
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
  /** Called after each frame is drawn. */
  onFrameShown?: (frameIndex: number, timeTicks: number) => void;
}

/** One frame drawn during playback. Times are in milliseconds. */
export interface ShownFrame {
  /** Its slot, counted from the first frame of the plan. */
  slot: number;
  frameIndex: number;
  timeTicks: number;
  /** From asking the back end to having the bytes in the web view. */
  roundTripMilliseconds: number;
  /** The engine's own times, from the answer. */
  waitingMilliseconds: number;
  renderingMilliseconds: number;
  encodingMilliseconds: number;
  /** What the round trip spent outside the engine: Tauri's IPC and the web view. */
  transferMilliseconds: number;
  bytes: number;
  frameWidth: number;
  frameHeight: number;
  /** Reading the answer's header and planes. */
  decodeMilliseconds: number;
  /** Uploading the planes to WebGL and drawing (JavaScript's side). */
  drawMilliseconds: number;
  /** The time of the animation frame the frame was drawn in. */
  shownAt: number;
  /** Drawn after its slot had ended. */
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

  const waiting: AskedFrame[] = [];
  let nextSlot = 0;
  const askAhead = () => {
    while (waiting.length < plan.framesAhead && nextSlot < plan.frameCount) {
      const slot = nextSlot;
      nextSlot += 1;
      const frameIndex = plan.firstFrameIndex + slot;
      if (dependencies.now() > slotEnd(slot) - tolerance) {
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
    askAhead();
    if (!answer.succeeded) {
      record.failures.push({ frameIndex: asked.frameIndex, message: answer.message });
      continue;
    }
    const decodeStartedAt = dependencies.now();
    const decoded = decodeTimedPreviewFrame(answer.buffer);
    const decodeMilliseconds = dependencies.now() - decodeStartedAt;

    let paintTime = await dependencies.nextPaint();
    while (paintTime < slotStart(asked.slot) - tolerance && !isStopRequested()) {
      paintTime = await dependencies.nextPaint();
    }
    if (isStopRequested()) {
      record.stopped = true;
      break;
    }
    const drawStartedAt = dependencies.now();
    dependencies.drawFrame(decoded);
    const drawMilliseconds = dependencies.now() - drawStartedAt;
    clockStart ??= paintTime - asked.slot * slotMilliseconds;
    const roundTripMilliseconds = answer.receivedAt - asked.requestedAt;
    const { waitingMilliseconds, renderingMilliseconds, encodingMilliseconds } = decoded.timings;
    record.shown.push({
      slot: asked.slot,
      frameIndex: asked.frameIndex,
      timeTicks: asked.timeTicks,
      roundTripMilliseconds,
      waitingMilliseconds,
      renderingMilliseconds,
      encodingMilliseconds,
      transferMilliseconds: roundTripMilliseconds - waitingMilliseconds - renderingMilliseconds - encodingMilliseconds,
      bytes: decoded.byteLength,
      frameWidth: decoded.frame.width,
      frameHeight: decoded.frame.height,
      decodeMilliseconds,
      drawMilliseconds,
      shownAt: paintTime,
      late: paintTime >= slotEnd(asked.slot) - tolerance,
    });
    plan.onFrameShown?.(asked.frameIndex, asked.timeTicks);
    askAhead();
  }
  return record;
}

function messageOf(error: unknown): string {
  if (typeof error === "object" && error !== null && "details" in error) {
    return String((error as { details: unknown }).details);
  }
  return error instanceof Error ? error.message : String(error);
}
