import { describe, expect, it } from "vitest";

import { ticksOfFrame, type FrameRate } from "../time/ticks";
import { PlaybackFrames, frameStepFor, framesAheadFor, type PlaybackFramePlan } from "./playbackFrames";

const THIRTY_FPS: FrameRate = { numerator: 30, denominator: 1 };
const FRAMES_AHEAD_AT_30_FPS = 6;

/** A request the test answers when it wants. */
interface PendingRequest {
  frameIndex: number;
  answer(): void;
  fail(error: unknown): void;
}

/** Playback frames whose back end and clock the test drives; frames are their own index. */
function playbackWith(plan: Partial<PlaybackFramePlan> = {}) {
  const requests: PendingRequest[] = [];
  const drawn: number[] = [];
  const failures: unknown[] = [];
  let now = 0;
  const frames = new PlaybackFrames<number>(
    { frameRate: THIRTY_FPS, speed: 1, durationTicks: ticksOfFrame(300, THIRTY_FPS), ...plan },
    {
      requestFrame(timeTicks) {
        const frameIndex = Math.round(timeTicks / ticksOfFrame(1, THIRTY_FPS));
        return new Promise<number>((resolve, reject) => {
          requests.push({ frameIndex, answer: () => resolve(frameIndex), fail: reject });
        });
      },
      draw: (frame) => drawn.push(frame),
      onFailure: (error) => failures.push(error),
      isSuperseded: (error) => error === "superseded",
      now: () => now,
    },
  );
  return {
    frames,
    requests,
    drawn,
    failures,
    asked: () => requests.map((request) => request.frameIndex),
    setNow(milliseconds: number) {
      now = milliseconds;
    },
    /** Answers the request for `frameIndex`, then lets the answer land. */
    async answer(frameIndex: number) {
      const request = requests.find((candidate) => candidate.frameIndex === frameIndex);
      request?.answer();
      await settle();
    },
  };
}

/** Lets answered promises run their callbacks. */
async function settle(): Promise<void> {
  for (let turn = 0; turn < 5; turn += 1) {
    await Promise.resolve();
  }
}

const at = (frameIndex: number) => ticksOfFrame(frameIndex, THIRTY_FPS);

describe("framesAheadFor", () => {
  it("asks about 200 ms of the edit ahead, within limits", () => {
    expect(framesAheadFor(THIRTY_FPS)).toBe(FRAMES_AHEAD_AT_30_FPS);
    expect(framesAheadFor({ numerator: 60, denominator: 1 })).toBe(12);
    expect(framesAheadFor({ numerator: 30_000, denominator: 1_001 })).toBe(6);
    expect(framesAheadFor({ numerator: 1, denominator: 1 })).toBe(3);
    expect(framesAheadFor({ numerator: 240, denominator: 1 })).toBe(12);
  });
});

describe("frameStepFor", () => {
  it("follows the speed while the back end keeps up", () => {
    expect(frameStepFor(THIRTY_FPS, 1, undefined)).toBe(1);
    expect(frameStepFor(THIRTY_FPS, 2, undefined)).toBe(2);
    expect(frameStepFor(THIRTY_FPS, -4, undefined)).toBe(4);
    expect(frameStepFor(THIRTY_FPS, 1, 30)).toBe(1);
    // A little slower than the edit: the few frames that come too late are dropped.
    expect(frameStepFor(THIRTY_FPS, 1, 40)).toBe(1);
  });

  it("skips frames evenly when the back end needs more than a frame's time", () => {
    expect(frameStepFor(THIRTY_FPS, 1, 45)).toBe(2);
    expect(frameStepFor(THIRTY_FPS, 1, 100)).toBe(3);
    expect(frameStepFor(THIRTY_FPS, 2, 45)).toBe(3);
    expect(frameStepFor({ numerator: 60, denominator: 1 }, 1, 30)).toBe(2);
  });
});

describe("PlaybackFrames", () => {
  it("asks the next frames from the playhead's, in order, and no more until one is drawn", async () => {
    const playback = playbackWith();
    playback.frames.showAt(at(10) + 5, false);
    expect(playback.asked()).toEqual([10, 11, 12, 13, 14, 15]);

    await playback.answer(11);
    playback.frames.showAt(at(10) + 9, true);
    expect(playback.drawn).toEqual([]);
    expect(playback.asked()).toHaveLength(FRAMES_AHEAD_AT_30_FPS);
  });

  it("draws each frame once the playhead reaches it, then asks the next", async () => {
    const playback = playbackWith();
    playback.frames.showAt(at(10), false);
    await playback.answer(10);
    expect(playback.drawn).toEqual([10]);
    expect(playback.asked().at(-1)).toBe(16);

    await playback.answer(11);
    expect(playback.drawn).toEqual([10]);
    playback.frames.showAt(at(11) - 1, true);
    expect(playback.drawn).toEqual([10]);
    playback.frames.showAt(at(11), true);
    expect(playback.drawn).toEqual([10, 11]);
    expect(playback.asked().at(-1)).toBe(17);
  });

  it("draws only the latest of several frames due, and drops a frame whose time has passed", async () => {
    const playback = playbackWith();
    playback.frames.showAt(at(10), false);
    await playback.answer(10);
    await playback.answer(12);
    await playback.answer(13);
    playback.frames.showAt(at(13) + 3, true);
    expect(playback.drawn).toEqual([10, 13]);

    // Frame 11 comes after its time: never drawn.
    await playback.answer(11);
    playback.frames.showAt(at(13) + 9, true);
    expect(playback.drawn).toEqual([10, 13]);
  });

  it("plays backwards and faster by skipping frames", async () => {
    const playback = playbackWith({ speed: -2 });
    playback.frames.showAt(at(20) + 7, false);
    expect(playback.asked()).toEqual([20, 18, 16, 14, 12, 10]);

    await playback.answer(20);
    await playback.answer(18);
    expect(playback.drawn).toEqual([20]);
    playback.frames.showAt(at(19) - 1, true);
    expect(playback.drawn).toEqual([20, 18]);
  });

  it("never asks a frame past the end of the edit or before its start", () => {
    const forwards = playbackWith({ durationTicks: at(12) });
    forwards.frames.showAt(at(9), false);
    expect(forwards.asked()).toEqual([9, 10, 11]);

    const backwards = playbackWith({ speed: -1 });
    backwards.frames.showAt(at(2), false);
    expect(backwards.asked()).toEqual([2, 1, 0]);
  });

  it("asks further ahead when answers take longer than the edit plays", async () => {
    const playback = playbackWith();
    playback.frames.showAt(at(0), true);
    expect(playback.asked()).toEqual([0, 1, 2, 3, 4, 5]);

    // Each answer takes half a second: 15 frames of the edit.
    playback.setNow(500);
    playback.frames.showAt(at(15), true);
    await playback.answer(0);
    // The frame drawn is the latest that came; the next one asked is the
    // frame after the one expected under the playhead in half a second.
    expect(playback.drawn).toEqual([0]);
    expect(playback.asked().at(-1)).toBe(31);
  });

  it("asks every second frame once the back end takes two frames' time per frame", async () => {
    const playback = playbackWith();
    playback.frames.showAt(at(0), false);
    for (const [frameIndex, answeredAt] of [[0, 60], [1, 120], [2, 180]] as const) {
      playback.setNow(answeredAt);
      await playback.answer(frameIndex);
    }
    playback.frames.showAt(at(2), false);
    expect(playback.drawn).toEqual([0, 2]);
    expect(playback.asked()).toEqual([0, 1, 2, 3, 4, 5, 6, 7, 9]);
  });

  it("draws and asks nothing more once stopped", async () => {
    const playback = playbackWith();
    playback.frames.showAt(at(10), false);
    playback.frames.stop();
    await playback.answer(10);
    playback.frames.showAt(at(12), true);
    expect(playback.drawn).toEqual([]);
    expect(playback.asked()).toHaveLength(FRAMES_AHEAD_AT_30_FPS);
  });

  it("reports failures, but not frames a still frame replaced", async () => {
    const playback = playbackWith();
    playback.frames.showAt(at(10), false);
    playback.requests[0]?.fail("superseded");
    playback.requests[1]?.fail("the file is gone");
    await settle();
    expect(playback.failures).toEqual(["the file is gone"]);
    // The failed frames are replaced by the next ones.
    expect(playback.asked()).toEqual([10, 11, 12, 13, 14, 15, 16, 17]);
  });
});
