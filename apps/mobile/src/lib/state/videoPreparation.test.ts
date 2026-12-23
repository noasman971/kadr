import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type { VideoPreparation } from "../api/mobileBackend";

const backend = vi.hoisted(() => ({ videoPreparation: vi.fn<() => Promise<VideoPreparation>>() }));
vi.mock("../api/mobileBackend", () => backend);

const { PREPARATION_ASKED_EVERY, PreparedVideos } = await import("./videoPreparation.svelte");

describe("following the preparation of the videos", () => {
  beforeEach(() => {
    vi.useFakeTimers();
    backend.videoPreparation.mockReset();
  });
  afterEach(() => vi.useRealTimers());

  it("asks until every video is prepared, then says nothing more", async () => {
    backend.videoPreparation
      .mockResolvedValueOnce({ videoCount: 2, preparedCount: 0, fraction: 0.257, isPreviewSlower: true })
      .mockResolvedValueOnce({ videoCount: 2, preparedCount: 1, fraction: 0.9999, isPreviewSlower: true })
      .mockResolvedValueOnce({ videoCount: 2, preparedCount: 2, fraction: 1, isPreviewSlower: true });
    const prepared = new PreparedVideos();
    prepared.follow();
    await vi.advanceTimersByTimeAsync(0);
    expect(prepared.percent).toBe(25);
    await vi.advanceTimersByTimeAsync(PREPARATION_ASKED_EVERY);
    expect(prepared.percent).toBe(99);
    await vi.advanceTimersByTimeAsync(PREPARATION_ASKED_EVERY);
    expect(prepared.current).toBeNull();
    await vi.advanceTimersByTimeAsync(5 * PREPARATION_ASKED_EVERY);
    expect(backend.videoPreparation).toHaveBeenCalledTimes(3);
  });

  it("says nothing where the preview does not wait, and still knows what is left", async () => {
    backend.videoPreparation.mockResolvedValue({ videoCount: 1, preparedCount: 0, fraction: 0.4, isPreviewSlower: false });
    const prepared = new PreparedVideos();
    prepared.follow();
    await vi.advanceTimersByTimeAsync(0);
    expect(prepared.percent).toBeNull();
    expect(prepared.current?.fraction).toBe(0.4);
  });

  it("ignores an answer that comes once nobody follows it", async () => {
    backend.videoPreparation.mockResolvedValue({ videoCount: 2, preparedCount: 0, fraction: 0, isPreviewSlower: true });
    const prepared = new PreparedVideos();
    prepared.follow()();
    await vi.advanceTimersByTimeAsync(2 * PREPARATION_ASKED_EVERY);
    expect(prepared.current).toBeNull();
    expect(backend.videoPreparation).toHaveBeenCalledTimes(1);
  });
});
