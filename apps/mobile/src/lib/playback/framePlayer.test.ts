import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { ENGINE_TIMINGS_LENGTH } from "../api/timedPreviewFrame";
import { playFrames, type PlaybackPlan, type PlayerDependencies } from "./framePlayer";

const FPS_30 = { numerator: 30, denominator: 1 };
/** A 60 Hz screen. */
const REFRESH_MILLISECONDS = 1_000 / 60;

/** The simulated device's clock origin, in milliseconds since the Unix epoch. */
const CLOCK_ORIGIN = 1_796_390_000_000;

/**
 * A timed 2 × 2 frame whose engine timings say it waited `waitingMilliseconds`
 * and took `renderingMilliseconds`, the back end having received its request
 * at `receivedAt` (a `performance.now()` time).
 */
function timedFrame(waitingMilliseconds: number, renderingMilliseconds: number, receivedAt: number): ArrayBuffer {
  const bytes = new Uint8Array(ENGINE_TIMINGS_LENGTH + 8 + 4 + 1 + 1);
  const view = new DataView(bytes.buffer);
  view.setUint32(0, Math.round(waitingMilliseconds * 1_000), true);
  view.setUint32(4, Math.round(renderingMilliseconds * 1_000), true);
  view.setFloat64(12, CLOCK_ORIGIN + receivedAt, true);
  view.setUint32(ENGINE_TIMINGS_LENGTH, 2, true);
  view.setUint32(ENGINE_TIMINGS_LENGTH + 4, 2, true);
  return bytes.buffer;
}

/**
 * A back end with one preview thread taking `renderingMilliseconds` per frame,
 * whose requests take `requestLegMilliseconds` to arrive and answers
 * `answerLegMilliseconds` to reach the web view, a GPU taking
 * `gpuMilliseconds` to draw a frame, and a screen refreshing at 60 Hz. Uses
 * Vitest's fake clock, which counts whole milliseconds.
 */
function simulatedApp(
  renderingMilliseconds: number,
  answerLegMilliseconds: number,
  { requestLegMilliseconds = 0, gpuMilliseconds = 1 } = {},
) {
  let engineFreeAt = 0;
  const drawn: number[] = [];
  const dependencies: PlayerDependencies = {
    requestFrame: () => {
      const now = performance.now();
      const receivedAt = now + requestLegMilliseconds;
      const startedAt = Math.max(receivedAt, engineFreeAt);
      engineFreeAt = startedAt + renderingMilliseconds;
      const answeredAt = engineFreeAt + answerLegMilliseconds;
      const delay = Math.max(1, Math.ceil(answeredAt - now));
      const frame = timedFrame(startedAt - receivedAt, renderingMilliseconds, receivedAt);
      return new Promise((resolve) => setTimeout(() => resolve(frame), delay));
    },
    drawFrame: () => {
      drawn.push(performance.now());
      return new Promise((resolve) => setTimeout(() => resolve(performance.now()), gpuMilliseconds));
    },
    now: () => performance.now(),
    clockOriginEpochMilliseconds: CLOCK_ORIGIN,
    nextPaint: () => {
      const now = performance.now();
      const nextRefresh = (Math.floor(now / REFRESH_MILLISECONDS + 1e-6) + 1) * REFRESH_MILLISECONDS;
      // The fake clock counts whole milliseconds: wait at least one.
      const delay = Math.max(1, Math.ceil(nextRefresh - now));
      return new Promise((resolve) => setTimeout(() => resolve(performance.now()), delay));
    },
  };
  return { dependencies, drawn };
}

function plan(changes: Partial<PlaybackPlan> = {}): PlaybackPlan {
  return {
    frameRate: FPS_30,
    firstFrameIndex: 0,
    frameCount: 60,
    size: { width: 1080, height: 608 },
    framesAhead: 2,
    ...changes,
  };
}

describe("playFrames", () => {
  beforeEach(() => {
    vi.useFakeTimers();
  });

  afterEach(() => {
    vi.useRealTimers();
  });

  it("shows every frame in its slot when the engine keeps up", async () => {
    const app = simulatedApp(10, 5);

    const playing = playFrames(plan(), app.dependencies);
    await vi.runAllTimersAsync();
    const record = await playing;

    expect(record.shown).toHaveLength(60);
    expect(record.skippedFrameIndices).toEqual([]);
    expect(record.shown.filter((frame) => frame.late)).toEqual([]);
    const intervals = record.shown.slice(1).map((frame, index) => frame.shownAt - (record.shown[index]?.shownAt ?? 0));
    for (const interval of intervals) {
      // The fake clock counts whole milliseconds.
      expect(Math.abs(interval - 1_000 / 30)).toBeLessThan(2);
    }
    expect(record.shown[0]?.renderingMilliseconds).toBe(10);
    expect(record.shown[0]?.transferMilliseconds).toBeGreaterThanOrEqual(5);
    expect(record.shown[0]?.uploadAndDrawMilliseconds).toBe(1);
  });

  it("splits the transfer into its two legs and adds the GPU's time to the cost Tauri adds", async () => {
    const app = simulatedApp(10, 6, { requestLegMilliseconds: 3, gpuMilliseconds: 2 });

    const playing = playFrames(plan({ frameCount: 1, framesAhead: 1 }), app.dependencies);
    await vi.runAllTimersAsync();
    const [frame] = (await playing).shown;

    expect(frame?.requestLegMilliseconds).toBe(3);
    // The fake clock rounds the answer's arrival up to a whole millisecond.
    expect(frame?.answerLegMilliseconds).toBeGreaterThanOrEqual(6);
    expect(frame?.answerLegMilliseconds).toBeLessThan(7);
    expect(frame?.transferMilliseconds).toBeCloseTo((frame?.requestLegMilliseconds ?? 0) + (frame?.answerLegMilliseconds ?? 0));
    expect(frame?.uploadAndDrawMilliseconds).toBe(2);
    expect(frame?.tauriCostMilliseconds).toBeCloseTo((frame?.transferMilliseconds ?? 0) + 2);
  });

  it("counts a frame late when the GPU finishes it after its slot, even if it was drawn in time", async () => {
    const app = simulatedApp(10, 5, { gpuMilliseconds: 40 });

    const playing = playFrames(plan({ frameCount: 10 }), app.dependencies);
    await vi.runAllTimersAsync();
    const record = await playing;

    expect(record.skippedFrameIndices).toEqual([]);
    expect(record.shown).toHaveLength(10);
    expect(record.shown.every((frame) => frame.late)).toBe(true);
  });

  it("skips frames to stay in time when the engine is too slow", async () => {
    const app = simulatedApp(50, 5);

    const playing = playFrames(plan(), app.dependencies);
    await vi.runAllTimersAsync();
    const record = await playing;

    const dropped = record.skippedFrameIndices.length + record.shown.filter((frame) => frame.late).length;
    expect(dropped).toBeGreaterThan(10);
    expect(record.shown.length).toBeLessThan(60);
    // Playback took about as long as the 60 slots, not 60 × 50 ms.
    const lastShown = record.shown[record.shown.length - 1]?.shownAt ?? 0;
    expect(lastShown - (record.shown[0]?.shownAt ?? 0)).toBeLessThan(2_200);
  });

  it("skips the frames expected after their slot, so those it shows come on time", async () => {
    const play = async (skipsFramesExpectedLate: boolean) => {
      const app = simulatedApp(50, 40);
      const playing = playFrames(plan({ frameCount: 90, skipsFramesExpectedLate }), app.dependencies);
      await vi.runAllTimersAsync();
      const record = await playing;
      return { shown: record.shown.length, late: record.shown.filter((frame) => frame.late).length };
    };

    // Each answer takes 90 ms or more: asked when its slot is still to come, a
    // frame arrives after it has ended unless the player looks a round trip ahead.
    const asBefore = await play(false);
    expect(asBefore.late / asBefore.shown).toBeGreaterThan(0.5);
    const lookingAhead = await play(true);
    expect(lookingAhead.late / lookingAhead.shown).toBeLessThan(0.1);
    // As many frames on time as the engine can make (20 a second, of 30).
    expect(lookingAhead.shown - lookingAhead.late).toBeGreaterThan(asBefore.shown - asBefore.late);
    expect(lookingAhead.shown).toBeGreaterThan(30);
  });

  it("stops when asked", async () => {
    const app = simulatedApp(5, 5);
    let shownCount = 0;

    const playing = playFrames(
      plan({
        shouldStop: () => shownCount >= 10,
        onFrameShown: () => {
          shownCount += 1;
        },
      }),
      app.dependencies,
    );
    await vi.runAllTimersAsync();
    const record = await playing;

    expect(record.stopped).toBe(true);
    expect(record.shown).toHaveLength(10);
  });

  it("asks for no more frames once stopped, so a seek does not wait behind them", async () => {
    // Frames 0 and 1 are asked at once; frame 0's answer comes at 10 ms.
    const app = simulatedApp(5, 5);
    const asked: number[] = [];
    let stopped = false;

    const playing = playFrames(plan({ framesAhead: 2, shouldStop: () => stopped }), {
      ...app.dependencies,
      requestFrame: (timeTicks, size) => {
        asked.push(timeTicks);
        return app.dependencies.requestFrame(timeTicks, size);
      },
    });
    // The pause comes while frame 0 is on its way.
    setTimeout(() => {
      stopped = true;
    }, 8);
    await vi.runAllTimersAsync();
    const record = await playing;

    expect(record.stopped).toBe(true);
    expect(record.shown).toEqual([]);
    expect(asked).toHaveLength(2);
  });

  it("shows each frame in the slot an outside clock gives, not from the first frame drawn", async () => {
    const app = simulatedApp(10, 5);
    // The sound starts 200 ms from now: the first frame waits for it.
    const soundStartsAt = performance.now() + 200;

    const playing = playFrames(plan({ frameCount: 10, slotZeroStartsAt: () => soundStartsAt }), app.dependencies);
    await vi.runAllTimersAsync();
    const record = await playing;

    expect(record.shown).toHaveLength(10);
    expect(record.skippedFrameIndices).toEqual([]);
    for (const frame of record.shown) {
      const slotStart = soundStartsAt + (frame.slot * 1_000) / 30;
      expect(frame.shownAt).toBeGreaterThanOrEqual(slotStart - 4);
      // Drawn in the first screen refresh of its slot.
      expect(frame.shownAt - slotStart).toBeLessThan(REFRESH_MILLISECONDS + 1);
    }
  });

  it("skips the frames whose sound has already been heard when the outside clock is ahead", async () => {
    const app = simulatedApp(10, 5);
    // The sound started 500 ms ago: the first 15 slots are over.
    const soundStartedAt = performance.now() - 500;

    const playing = playFrames(plan({ frameCount: 30, slotZeroStartsAt: () => soundStartedAt }), app.dependencies);
    await vi.runAllTimersAsync();
    const record = await playing;

    expect(record.skippedFrameIndices.slice(0, 15)).toEqual([...Array(15).keys()]);
    const firstShown = record.shown[0];
    expect(firstShown?.frameIndex).toBeGreaterThanOrEqual(15);
    expect(record.shown.filter((frame) => frame.late)).toEqual([]);
  });

  it("follows the outside clock when it moves, and keeps its last word when it stops knowing", async () => {
    const app = simulatedApp(10, 5);
    const soundStartsAt = performance.now() + 50;
    let shownCount = 0;
    // After three frames the sound is found 100 ms later than thought (an
    // output's latency), then the clock stops answering.
    const slotZeroStartsAt = () => {
      if (shownCount < 3) {
        return soundStartsAt;
      }
      return shownCount < 6 ? soundStartsAt + 100 : undefined;
    };

    const playing = playFrames(
      plan({
        frameCount: 10,
        slotZeroStartsAt,
        onFrameShown: () => {
          shownCount += 1;
        },
      }),
      app.dependencies,
    );
    await vi.runAllTimersAsync();
    const record = await playing;

    expect(record.shown).toHaveLength(10);
    const lastFrame = record.shown[9];
    const fourthFrame = record.shown[3];
    // The later frames keep to the moved clock.
    expect(fourthFrame?.shownAt).toBeGreaterThanOrEqual(soundStartsAt + 100 + (3 * 1_000) / 30 - 4);
    expect(lastFrame?.shownAt).toBeGreaterThanOrEqual(soundStartsAt + 100 + (9 * 1_000) / 30 - 4);
    expect(lastFrame?.shownAt).toBeLessThan(soundStartsAt + 100 + (10 * 1_000) / 30);
  });

  it("records the frames the back end could not make", async () => {
    const app = simulatedApp(5, 5);
    const failing: PlayerDependencies = {
      ...app.dependencies,
      requestFrame: () => Promise.reject({ code: "previewFailed", details: "the decoder stopped" }),
    };

    const playing = playFrames(plan({ frameCount: 3 }), failing);
    await vi.runAllTimersAsync();
    const record = await playing;

    expect(record.failures).toEqual([
      { frameIndex: 0, message: "the decoder stopped" },
      { frameIndex: 1, message: "the decoder stopped" },
      { frameIndex: 2, message: "the decoder stopped" },
    ]);
  });
});
