import { describe, expect, it } from "vitest";

import { MAXIMUM_CACHED_THUMBNAILS, ThumbnailCache, type ThumbnailRequest } from "./thumbnailCache";

/** A back end whose answers the test gives by hand. */
function fakeSource() {
  const asked: Array<{ request: ThumbnailRequest; answer: (picture: string) => void; fail: () => void }> = [];
  let arrivals = 0;
  const source = {
    fetchThumbnail: (request: ThumbnailRequest) =>
      new Promise<string>((resolve, reject) => {
        asked.push({ request, answer: resolve, fail: () => reject(new Error("unreadable")) });
      }),
    onArrived: () => {
      arrivals += 1;
    },
  };
  return { source, asked, arrivals: () => arrivals };
}

function request(sourceTimeTicks: number, filePath = "Media/VID_1.mp4", mediaId = 1): ThumbnailRequest {
  return { mediaId, filePath, sourceTimeTicks, maxWidth: 120, maxHeight: 200 };
}

/** Lets the promises' handlers run. */
const settle = () => new Promise((resolve) => setTimeout(resolve, 0));

describe("the timeline's thumbnail cache", () => {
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

  it("does not ask again for a file that could not be read", async () => {
    const { source, asked, arrivals } = fakeSource();
    const cache = new ThumbnailCache(source);
    cache.thumbnailFor(request(0));
    asked[0]?.fail();
    await settle();
    expect(cache.thumbnailFor(request(0))).toBeUndefined();
    expect(asked).toHaveLength(1);
    expect(arrivals()).toBe(0);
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
