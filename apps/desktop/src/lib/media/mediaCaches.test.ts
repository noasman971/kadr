import { beforeEach, describe, expect, it, vi } from "vitest";

import type { RgbaPicture, Waveform } from "../api/binaryMessages";

const backend = vi.hoisted(() => ({
  getThumbnail: vi.fn<(mediaId: number, timeTicks: number, width: number, height: number) => Promise<RgbaPicture>>(),
  getWaveform: vi.fn<(mediaId: number) => Promise<Waveform>>(),
}));

vi.mock("../api/backend", () => ({ backend }));

const { filesLookedAt, lookAtFilesAgain, thumbnailOf, waveformOf } = await import("./mediaCaches.svelte");

const picture = (): RgbaPicture => ({ width: 1, height: 1, pixels: new Uint8ClampedArray(4) });
const waveform = (): Waveform => ({ peaksPerSecond: 100, peaks: new Uint8Array(1) });
const request = { mediaId: 1, filePath: "video.mp4", sourceTimeTicks: 0, maxWidth: 160, maxHeight: 90 };

beforeEach(async () => {
  // Every answer comes before the next test, which starts with nothing kept.
  await new Promise((resolve) => setTimeout(resolve, 0));
  lookAtFilesAgain();
  vi.clearAllMocks();
  backend.getThumbnail.mockImplementation(() => Promise.resolve(picture()));
  backend.getWaveform.mockImplementation(() => Promise.resolve(waveform()));
});

describe("thumbnails and waveforms kept by the page", () => {
  it("asks for each one once", async () => {
    const first = await thumbnailOf(request);
    expect(await thumbnailOf(request)).toBe(first);
    await thumbnailOf({ ...request, sourceTimeTicks: 1 });
    expect(backend.getThumbnail).toHaveBeenCalledTimes(2);
    await waveformOf(1, "video.mp4");
    await waveformOf(1, "video.mp4");
    expect(backend.getWaveform).toHaveBeenCalledTimes(1);
  });

  it("asks again once the user comes back from another program, where a file may have changed", async () => {
    const before = filesLookedAt();
    const old = await thumbnailOf(request);
    await waveformOf(1, "video.mp4");
    lookAtFilesAgain();
    expect(filesLookedAt()).not.toBe(before);
    expect(await thumbnailOf(request)).not.toBe(old);
    await waveformOf(1, "video.mp4");
    expect(backend.getThumbnail).toHaveBeenCalledTimes(2);
    expect(backend.getWaveform).toHaveBeenCalledTimes(2);
  });

  it("does not ask again for what is still being made, however many times the user comes back", async () => {
    let answer: (picture: RgbaPicture) => void = () => undefined;
    backend.getThumbnail.mockImplementationOnce(() => new Promise((resolve) => (answer = resolve)));
    const slow = thumbnailOf(request);
    const shown = await thumbnailOf({ ...request, sourceTimeTicks: 1 });
    for (let returns = 0; returns < 3; returns += 1) {
      lookAtFilesAgain();
      expect(thumbnailOf(request)).toBe(slow);
    }
    // The one that was there is asked again.
    expect(await thumbnailOf({ ...request, sourceTimeTicks: 1 })).not.toBe(shown);
    expect(backend.getThumbnail).toHaveBeenCalledTimes(3);

    // Answered, it is asked again at the next return.
    answer(picture());
    await slow;
    lookAtFilesAgain();
    expect(thumbnailOf(request)).not.toBe(slow);
    expect(backend.getThumbnail).toHaveBeenCalledTimes(4);
  });

  it("forgets a request that failed, not the one that took its place", async () => {
    let failFirst: (reason: Error) => void = () => undefined;
    backend.getThumbnail.mockImplementationOnce(() => new Promise((_, reject) => (failFirst = reject)));
    const failed = thumbnailOf(request);
    // Many others push it out, then it is asked again.
    for (let sourceTimeTicks = 1; sourceTimeTicks <= 600; sourceTimeTicks += 1) {
      void thumbnailOf({ ...request, sourceTimeTicks });
    }
    const second = thumbnailOf(request);
    expect(second).not.toBe(failed);
    failFirst(new Error("the file was being replaced"));
    await expect(failed).rejects.toThrow();
    expect(thumbnailOf(request)).toBe(second);

    backend.getWaveform.mockImplementationOnce(() => Promise.reject(new Error("no sound")));
    await expect(waveformOf(2, "other.mp4")).rejects.toThrow();
    await waveformOf(2, "other.mp4");
    expect(backend.getWaveform).toHaveBeenCalledTimes(2);
  });
});
