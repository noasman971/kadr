import { describe, expect, it } from "vitest";

import type { CopyEstimate } from "../api/types";
import { copiedPercentOf, copySentenceOf, estimatedBytesWithCopies } from "./copying";

const PART: CopyEstimate = {
  videoCodec: "h264",
  copiedSeconds: 30,
  copiedSizeInBytes: 60_000_000,
  durationSeconds: 40,
  mainReason: "edited",
};
const NONE: CopyEstimate = {
  videoCodec: null,
  copiedSeconds: 0,
  copiedSizeInBytes: 0,
  durationSeconds: 40,
  mainReason: "pictureSize",
};

describe("what is said of the parts copied", () => {
  it("tells how much, or that it is everything", () => {
    expect(copySentenceOf(PART)).toEqual({ key: "export.copy.part", copiedSeconds: 30, durationSeconds: 40 });
    expect(copySentenceOf({ ...PART, copiedSeconds: 39.98 }).key).toBe("export.copy.all");
  });

  it("tells why nothing is copied", () => {
    expect(copySentenceOf(NONE).key).toBe("export.copy.none.pictureSize");
    expect(copySentenceOf({ ...NONE, mainReason: "otherKind" }).key).toBe("export.copy.none.video");
    expect(copySentenceOf({ ...NONE, mainReason: null }).key).toBe("export.copy.none.edited");
  });
});

describe("the size of a file with copies", () => {
  it("adds the videos' own weight to that of the rest, encoded as heavy as they are", () => {
    expect(estimatedBytesWithCopies(PART, 20_000_000)).toBe(80_000_000);
  });

  it("follows a quality chosen heavier than the videos", () => {
    expect(estimatedBytesWithCopies(PART, 200_000_000)).toBe(110_000_000);
  });

  it("is the usual one when nothing is copied, and unknown when the videos do not say", () => {
    expect(estimatedBytesWithCopies(NONE, 20_000_000)).toBe(20_000_000);
    expect(estimatedBytesWithCopies({ ...PART, copiedSizeInBytes: null }, 20_000_000)).toBeNull();
  });
});

describe("the share copied of a finished export", () => {
  it("is 100 only when nothing was encoded", () => {
    expect(copiedPercentOf({ copiedFrameCount: 999, frameCount: 1000 })).toBe(99);
    expect(copiedPercentOf({ copiedFrameCount: 1000, frameCount: 1000 })).toBe(100);
    expect(copiedPercentOf({ copiedFrameCount: 0, frameCount: 0 })).toBe(0);
  });
});
