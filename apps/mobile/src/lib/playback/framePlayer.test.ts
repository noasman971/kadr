import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { ENGINE_TIMINGS_LENGTH } from "../api/timedPreviewFrame";
import { playFrames, type PlaybackPlan, type PlayerDependencies } from "./framePlayer";

const FPS_30 = { numerator: 30, denominator: 1 };
/** A 60 Hz screen. */
const REFRESH_MILLISECONDS = 1_000 / 60;

/** A timed 2 × 2 frame whose engine timings say `renderingMilliseconds`. */
function timedFrame(renderingMilliseconds: number): ArrayBuffer {
  const bytes = new Uint8Array(ENGINE_TIMINGS_LENGTH + 8 + 4 + 1 + 1);
  const view = new DataView(bytes.buffer);
  view.setUint32(4, Math.round(renderingMilliseconds * 1_000), true);
  view.setUint32(ENGINE_TIMINGS_LENGTH, 2, true);
  view.setUint32(ENGINE_TIMINGS_LENGTH + 4, 2, true);
  return bytes.buffer;
}

/**
 * A back end with one preview thread taking `renderingMilliseconds` per frame,
 * whose answers then take `transferMilliseconds` to reach the web view, and a
 * screen refreshing at 60 Hz. Uses Vitest's fake clock.
 */
function simulatedApp(renderingMilliseconds: number, transferMilliseconds: number) {
  let engineFreeAt = 0;
  const drawn: number[] = [];
  const dependencies: PlayerDependencies = {
    requestFrame: () => {
      const now = performance.now();
      engineFreeAt = Math.max(now, engineFreeAt) + renderingMilliseconds;
      const answeredAt = engineFreeAt + transferMilliseconds;
      const delay = Math.max(1, Math.ceil(answeredAt - now));
      return new Promise((resolve) => setTimeout(() => resolve(timedFrame(renderingMilliseconds)), delay));
    },
    drawFrame: () => drawn.push(performance.now()),
    now: () => performance.now(),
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
