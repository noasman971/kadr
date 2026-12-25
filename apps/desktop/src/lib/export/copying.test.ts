import { describe, expect, it } from "vitest";

import type { CopyEstimate } from "../api/types";
import type { CopyAnswer } from "./copying";
import { copiedMegabitsPerSecond, copiedPercentOf, copiesIn, copySentenceOf, estimatedBytesWithCopies } from "./copying";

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
  /** As the apps write lengths: in whole seconds. */
  const inWords = (seconds: number) => `${Math.round(seconds)} s`;
  const keyOf = (answer: CopyAnswer, isOn = true) => copySentenceOf(isOn, answer, inWords).key;

  it("tells how much, or that it is everything", () => {
    expect(copySentenceOf(true, PART, inWords)).toEqual({ key: "export.copy.part", lengths: { copied: "30 s", total: "40 s" } });
    expect(keyOf({ ...PART, copiedSeconds: 39.98 })).toBe("export.copy.all");
  });

  it("never says that a length of the same length is copied", () => {
    expect(keyOf({ ...PART, copiedSeconds: 59.9, durationSeconds: 60 })).toBe("export.copy.nearlyAll");
    expect(keyOf({ ...PART, copiedSeconds: 60.2, durationSeconds: 60.4 })).toBe("export.copy.nearlyAll");
    expect(keyOf({ ...PART, copiedSeconds: 58, durationSeconds: 60 })).toBe("export.copy.part");
  });

  it("tells why nothing is copied", () => {
    expect(keyOf(NONE)).toBe("export.copy.none.pictureSize");
    expect(keyOf({ ...NONE, mainReason: "otherKind" })).toBe("export.copy.none.video");
    expect(keyOf({ ...NONE, mainReason: "noPlaceToStart" })).toBe("export.copy.none.noPlaceToStart");
    expect(keyOf({ ...NONE, mainReason: null })).toBe("export.copy.none.edited");
  });

  it("explains the choice while it is off, and promises nothing without an answer", () => {
    expect(keyOf(PART, false)).toBe("export.copy.hint");
    expect(keyOf("asking")).toBe("export.copy.looking");
    expect(keyOf("unknown")).toBe("export.copy.unknown");
  });

  it("knows what is copied only from an answer", () => {
    expect(copiesIn(PART)).toBe(PART);
    expect(copiesIn(NONE)).toBeNull();
    expect(copiesIn("asking")).toBeNull();
    expect(copiesIn("unknown")).toBeNull();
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

describe("how heavy the pictures copied are", () => {
  it("goes by their size and their length", () => {
    expect(copiedMegabitsPerSecond(PART)).toBe(16);
    expect(copiedMegabitsPerSecond({ ...PART, copiedSizeInBytes: null })).toBeNull();
    expect(copiedMegabitsPerSecond(NONE)).toBeNull();
  });
});

describe("the share copied of a finished export", () => {
  it("is 100 only when nothing was encoded", () => {
    expect(copiedPercentOf({ copiedFrameCount: 999, frameCount: 1000 })).toBe(99);
    expect(copiedPercentOf({ copiedFrameCount: 1000, frameCount: 1000 })).toBe(100);
    expect(copiedPercentOf({ copiedFrameCount: 0, frameCount: 0 })).toBe(0);
  });
});
