import { describe, expect, it } from "vitest";

import { TICKS_PER_SECOND } from "../time/ticks";
import { StillFrames } from "./stillFrames";

interface Request {
  seconds: number;
  isQuick: boolean;
  answer: () => Promise<void>;
  fail: (error: string) => Promise<void>;
}

/** A preview whose back end answers when the test says so. */
function previewOf(options: { isSlowToReach?: boolean } = {}) {
  const requests: Request[] = [];
  const drawn: string[] = [];
  const failures: unknown[] = [];
  const state = { seconds: 0, isPlaying: false };
  const settle = () => new Promise<void>((resolve) => setTimeout(resolve, 0));
  const frames = new StillFrames<{ timeTicks: number }, string>({
    wantedFrame: () => ({ timeTicks: state.seconds * TICKS_PER_SECOND }),
    isSlowToReach: () => options.isSlowToReach ?? true,
    isPlaybackRunning: () => state.isPlaying,
    requestFrame: (wanted, isQuick) =>
      new Promise((resolve, reject) => {
        const seconds = wanted.timeTicks / TICKS_PER_SECOND;
        requests.push({
          seconds,
          isQuick,
          answer: () => {
            resolve(`${isQuick ? "near" : "at"} ${seconds}`);
            return settle();
          },
          fail: (error) => {
            reject(error);
            return settle();
          },
        });
      }),
    draw: (frame) => drawn.push(frame),
    onFailure: (error) => failures.push(error),
    isSuperseded: (error) => error === "superseded",
  });
  return {
    drawn,
    failures,
    state,
    frames,
    showAt: (seconds: number) => {
      state.seconds = seconds;
      void frames.showWantedFrame();
    },
    /** The only request not answered yet. */
    next: (): Request => {
      const request = requests.shift();
      expect(request).toBeDefined();
      expect(requests).toEqual([]);
      return request as Request;
    },
    hasNoRequest: () => requests.length === 0,
  };
}

/** Shows the first frame, at the start, which is always the exact one. */
async function previewAtTheStart(options: { isSlowToReach?: boolean } = {}) {
  const preview = previewOf(options);
  preview.showAt(0);
  const first = preview.next();
  expect(first).toMatchObject({ seconds: 0, isQuick: false });
  await first.answer();
  preview.drawn.length = 0;
  return preview;
}

describe("the preview while the playhead is moved by hand", () => {
  it("asks for one frame at a time, and next for the newest position only", async () => {
    const preview = await previewAtTheStart();
    preview.showAt(0.1);
    const asked = preview.next();
    preview.showAt(0.2);
    preview.showAt(0.3);
    expect(preview.hasNoRequest()).toBe(true);
    await asked.answer();
    const newest = preview.next();
    expect(newest).toMatchObject({ seconds: 0.3, isQuick: false });
    await newest.answer();
    expect(preview.drawn).toEqual(["at 0.1", "at 0.3"]);
    expect(preview.hasNoRequest()).toBe(true);
  });

  it("shows a picture near a far position first, then the exact one once the playhead rests", async () => {
    const preview = await previewAtTheStart();
    preview.showAt(10);
    const near = preview.next();
    expect(near).toMatchObject({ seconds: 10, isQuick: true });
    // The playhead goes on meanwhile: near its newest position, then exact there.
    preview.showAt(20);
    await near.answer();
    const nearNewest = preview.next();
    expect(nearNewest).toMatchObject({ seconds: 20, isQuick: true });
    await nearNewest.answer();
    const exact = preview.next();
    expect(exact).toMatchObject({ seconds: 20, isQuick: false });
    await exact.answer();
    expect(preview.drawn).toEqual(["near 10", "near 20", "at 20"]);
    expect(preview.hasNoRequest()).toBe(true);
  });

  it("asks for the exact frame at once when it comes quickly", async () => {
    const preview = await previewAtTheStart({ isSlowToReach: false });
    preview.showAt(10);
    const exact = preview.next();
    expect(exact).toMatchObject({ seconds: 10, isQuick: false });
    await exact.answer();
    expect(preview.drawn).toEqual(["at 10"]);
    expect(preview.hasNoRequest()).toBe(true);
  });

  it("neither shows a near picture nor asks for a frame once the edit plays", async () => {
    const preview = await previewAtTheStart();
    preview.showAt(10);
    preview.state.isPlaying = true;
    preview.frames.leaveToPlayback();
    await preview.next().answer();
    expect(preview.drawn).toEqual([]);
    expect(preview.hasNoRequest()).toBe(true);

    // Paused far from there, where playback drew the exact frame: never a picture
    // from before in its place.
    preview.state.isPlaying = false;
    preview.showAt(17);
    expect(preview.next()).toMatchObject({ seconds: 17, isQuick: false });
  });

  it("asks for the exact frame when the near one cannot be made", async () => {
    const preview = await previewAtTheStart();
    preview.showAt(10);
    await preview.next().fail("no keyframe there");
    const exact = preview.next();
    expect(exact).toMatchObject({ seconds: 10, isQuick: false });
    expect(preview.failures).toEqual([]);
    await exact.fail("damaged file");
    expect(preview.failures).toEqual(["damaged file"]);
    expect(preview.hasNoRequest()).toBe(true);
  });

  it("goes on after a frame that failed or that a newer one replaced", async () => {
    const preview = await previewAtTheStart();
    preview.showAt(0.1);
    await preview.next().fail("superseded");
    expect(preview.failures).toEqual([]);
    preview.showAt(0.2);
    await preview.next().fail("damaged file");
    expect(preview.failures).toEqual(["damaged file"]);
    preview.showAt(0.3);
    await preview.next().answer();
    expect(preview.drawn).toEqual(["at 0.3"]);
  });
});
