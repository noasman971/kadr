import { afterEach, describe, expect, it, vi } from "vitest";

import {
  FIRST_RETRY_MILLISECONDS,
  LONGEST_RETRY_MILLISECONDS,
  MAXIMUM_CACHED_THUMBNAILS,
  ThumbnailCache,
  retryDelayAfter,
  type ThumbnailRequest,
} from "./thumbnailCache";

/** A back end whose answers the test gives by hand. */
function fakeSource() {
  const asked: Array<{ request: ThumbnailRequest; answer: (picture: string) => void; fail: () => void; drop: () => void }> = [];
  const forgotten: string[] = [];
  let arrivals = 0;
  const source = {
    fetchThumbnail: (request: ThumbnailRequest) =>
      new Promise<string>((resolve, reject) => {
        asked.push({
          request,
          answer: resolve,
          fail: () => reject(new Error("unreadable")),
          drop: () => reject({ code: "superseded", details: "many thumbnails were asked for after it" }),
        });
      }),
    onArrived: () => {
      arrivals += 1;
    },
    onForgotten: (picture: string) => {
      forgotten.push(picture);
    },
  };
  return { source, asked, forgotten, arrivals: () => arrivals };
}

function request(sourceTimeTicks: number, filePath = "Media/VID_1.mp4", mediaId = 1): ThumbnailRequest {
  return { mediaId, filePath, sourceTimeTicks, maxWidth: 120, maxHeight: 200 };
}

/** Lets the promises' handlers run. */
const settle = () => new Promise((resolve) => setTimeout(resolve, 0));

describe("the timeline's thumbnail cache", () => {
  afterEach(() => {
    vi.useRealTimers();
  });

  it("asks once, answers nothing meanwhile, then the picture", async () => {
    const { source, asked, arrivals } = fakeSource();
    const cache = new ThumbnailCache(source);
    expect(cache.thumbnailFor(request(0))).toBeUndefined();
    expect(cache.thumbnailFor(request(0))).toBeUndefined();
    expect(asked).toHaveLength(1);
    asked[0]?.answer("frame 0");
    await settle();
    expect(arrivals()).toBe(1);
    expect(cache.thumbnailFor(request(0))).toBe("frame 0");
    expect(asked).toHaveLength(1);
  });

  it("keeps thumbnails apart by file, moment and size", () => {
    const { source, asked } = fakeSource();
    const cache = new ThumbnailCache(source);
    cache.thumbnailFor(request(0));
    cache.thumbnailFor(request(0, "Media/VID_2.mp4", 2));
    cache.thumbnailFor(request(705_600_000));
    cache.thumbnailFor({ ...request(0), maxHeight: 100 });
    expect(asked).toHaveLength(4);
  });

  it("asks a thumbnail that failed again after a while, when it is still drawn", async () => {
    vi.useFakeTimers();
    const { source, asked, arrivals } = fakeSource();
    const cache = new ThumbnailCache(source);
    cache.thumbnailFor(request(0));
    asked[0]?.fail();
    await vi.advanceTimersByTimeAsync(FIRST_RETRY_MILLISECONDS - 1);
    expect(cache.thumbnailFor(request(0))).toBeUndefined();
    expect(asked).toHaveLength(1);
    expect(arrivals()).toBe(0);

    // Its moment has come: the timeline draws, and asks it.
    await vi.advanceTimersByTimeAsync(1);
    expect(arrivals()).toBe(1);
    expect(asked).toHaveLength(1);
    expect(cache.thumbnailFor(request(0))).toBeUndefined();
    expect(asked).toHaveLength(2);

    // It fails again: the next try waits twice as long, then gives the picture.
    asked[1]?.fail();
    await vi.advanceTimersByTimeAsync(2 * FIRST_RETRY_MILLISECONDS - 1);
    expect(arrivals()).toBe(1);
    await vi.advanceTimersByTimeAsync(1);
    cache.thumbnailFor(request(0));
    asked[2]?.answer("frame 0");
    await vi.advanceTimersByTimeAsync(0);
    expect(cache.thumbnailFor(request(0))).toBe("frame 0");
  });

  it("asks a thumbnail the back end dropped again when it is next drawn, without waiting", async () => {
    const { source, asked, arrivals } = fakeSource();
    const cache = new ThumbnailCache(source);
    cache.thumbnailFor(request(0));
    cache.thumbnailFor(request(1));
    asked[0]?.drop();
    await settle();
    // Out of sight, most often: nothing is drawn for it, and it takes no room.
    expect(arrivals()).toBe(0);
    expect(cache.size).toBe(1);
    expect(cache.thumbnailFor(request(0))).toBeUndefined();
    expect(asked).toHaveLength(3);
    asked[2]?.answer("frame 0");
    await settle();
    expect(cache.thumbnailFor(request(0))).toBe("frame 0");
  });

  it("waits longer after each failure, up to a minute", () => {
    expect([1, 2, 3].map(retryDelayAfter)).toEqual([2_000, 4_000, 8_000]);
    expect(retryDelayAfter(30)).toBe(LONGEST_RETRY_MILLISECONDS);
  });

  it("asks nothing again once cleared", async () => {
    vi.useFakeTimers();
    const { source, asked, arrivals } = fakeSource();
    const cache = new ThumbnailCache(source);
    cache.thumbnailFor(request(0));
    asked[0]?.fail();
    await vi.advanceTimersByTimeAsync(0);
    cache.clear();
    await vi.advanceTimersByTimeAsync(LONGEST_RETRY_MILLISECONDS);
    expect(arrivals()).toBe(0);
    expect(cache.size).toBe(0);
  });

  it("hands back every picture it gives up, once: cleared, too old, or come too late", async () => {
    const { source, asked, forgotten } = fakeSource();
    const cache = new ThumbnailCache(source);
    cache.thumbnailFor(request(0));
    cache.thumbnailFor(request(1));
    asked[0]?.answer("frame 0");
    await settle();
    cache.clear();
    expect(forgotten).toEqual(["frame 0"]);
    asked[1]?.answer("frame 1");
    await settle();
    expect(forgotten).toEqual(["frame 0", "frame 1"]);

    cache.thumbnailFor(request(0));
    asked[2]?.answer("new frame 0");
    await settle();
    for (let index = 1; index <= MAXIMUM_CACHED_THUMBNAILS; index += 1) {
      cache.thumbnailFor(request(index));
      asked[index + 2]?.answer(`new frame ${index}`);
    }
    await settle();
    expect(forgotten).toEqual(["frame 0", "frame 1", "new frame 0"]);
    expect(cache.thumbnailFor(request(1))).toBe("new frame 1");
  });

  it("drops the answers asked for before a clear, which another project's numbers would mislabel", async () => {
    const { source, asked, arrivals } = fakeSource();
    const cache = new ThumbnailCache(source);
    cache.thumbnailFor(request(0));
    cache.clear();
    // The new project's media 1 is another file, at the same moment.
    cache.thumbnailFor(request(0));
    asked[0]?.answer("the old project's frame");
    await settle();
    expect(cache.thumbnailFor(request(0))).toBeUndefined();
    expect(arrivals()).toBe(0);
    asked[1]?.answer("the new project's frame");
    await settle();
    expect(cache.thumbnailFor(request(0))).toBe("the new project's frame");
  });

  it("forgets the least recently used thumbnails past its limit", async () => {
    const { source, asked } = fakeSource();
    const cache = new ThumbnailCache(source);
    for (let index = 0; index <= MAXIMUM_CACHED_THUMBNAILS; index += 1) {
      cache.thumbnailFor(request(index));
      asked[index]?.answer(`frame ${index}`);
    }
    await settle();
    expect(cache.size).toBe(MAXIMUM_CACHED_THUMBNAILS);
    // The first was the least recently used: it is asked again.
    expect(cache.thumbnailFor(request(0))).toBeUndefined();
    expect(asked).toHaveLength(MAXIMUM_CACHED_THUMBNAILS + 2);
    expect(cache.thumbnailFor(request(MAXIMUM_CACHED_THUMBNAILS))).toBe(`frame ${MAXIMUM_CACHED_THUMBNAILS}`);
  });
});
