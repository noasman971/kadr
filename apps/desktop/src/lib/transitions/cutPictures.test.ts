import { beforeEach, describe, expect, it, vi } from "vitest";

import type { RgbaPicture } from "../api/binaryMessages";
import type { FrameOfFile } from "./cutFrames";

const answers = vi.hoisted(() => new Map<string, { answer: (picture: unknown) => void; fail: () => void }>());
const thumbnailOf = vi.hoisted(() =>
  vi.fn(
    ({ filePath }: { filePath: string }) =>
      new Promise((answer, fail) => answers.set(filePath, { answer, fail: () => fail(new Error("unreadable")) })),
  ),
);

vi.mock("../media/mediaCaches.svelte", () => ({ thumbnailOf }));
// No canvas here: a tile picture is named after what it was made of.
vi.mock("./tilePictures", () => ({
  EXAMPLE_LEAVING: "example before",
  EXAMPLE_ARRIVING: "example after",
  exampleTilePicture: (scene: string) => scene,
  tilePictureOfPixels: (picture: unknown) => picture,
}));

const { CutPictures } = await import("./cutPictures.svelte");

const frame = (filePath: string): FrameOfFile => ({
  mediaId: 1,
  filePath,
  sourceTimeTicks: 0,
  proportion: 16 / 9,
});
const answered = async (filePath: string): Promise<void> => {
  answers.get(filePath)?.answer(filePath as unknown as RgbaPicture);
  await new Promise((resolve) => setTimeout(resolve));
};

describe("the pictures of the cut", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    answers.clear();
  });

  it("are the example's without a cut, or beside a file that cannot be read", async () => {
    const pictures = new CutPictures(80);
    pictures.show(null);
    expect(pictures.pair).toEqual({ leaving: "example before", arriving: "example after" });
    expect(pictures.hasShownACut).toBe(false);

    pictures.show({ leaving: frame("a.mp4"), arriving: frame("lost.mp4") });
    answers.get("lost.mp4")?.fail();
    await answered("a.mp4");
    expect(pictures.pair).toEqual({ leaving: "a.mp4", arriving: "example after" });
    expect(pictures.hasShownACut).toBe(true);
  });

  it("are asked large enough for the tile's square, once for the same frames", () => {
    const pictures = new CutPictures(90);
    pictures.show({ leaving: frame("a.mp4"), arriving: frame("b.mp4") });
    pictures.show({ leaving: frame("a.mp4"), arriving: frame("b.mp4") });
    expect(thumbnailOf).toHaveBeenCalledTimes(2);
    expect(thumbnailOf.mock.calls[0]?.[0]).toMatchObject({ filePath: "a.mp4", maxWidth: 160, maxHeight: 160 });
  });

  it("never become those of a cut left before they came", async () => {
    const pictures = new CutPictures(80);
    pictures.show({ leaving: frame("older.mp4"), arriving: frame("older too.mp4") });
    pictures.show({ leaving: frame("a.mp4"), arriving: frame("b.mp4") });
    await answered("a.mp4");
    await answered("b.mp4");
    await answered("older.mp4");
    expect(pictures.pair).toEqual({ leaving: "a.mp4", arriving: "b.mp4" });
  });
});
