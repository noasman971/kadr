// What the export says of the parts of the videos it copies without encoding them again
// (decision record 0160): what would be copied, or why nothing would, and how heavy the
// file gets. Shared with the phone; the figures come from the back end
// (`copy_estimate.rs`).

import type { CopyEstimate, EncodedReason } from "../api/types";
import type { MessageKey } from "../i18n/messages.en";

const NOTHING_COPIED: Record<EncodedReason, MessageKey> = {
  edited: "export.copy.none.edited",
  pictureSize: "export.copy.none.pictureSize",
  frameRate: "export.copy.none.frameRate",
  nearCut: "export.copy.none.nearCut",
  noPlaceToStart: "export.copy.none.noPlaceToStart",
  otherKind: "export.copy.none.video",
  video: "export.copy.none.video",
};

/** Less than this is not worth telling apart from the whole: a few pictures at a cut. */
const NEGLIGIBLE_SECONDS = 0.05;

/**
 * What is known of what would be copied: the back end's answer, `"asking"` until it comes,
 * or `"unknown"` when it could not tell. The export copies what it can all the same.
 */
export type CopyAnswer = CopyEstimate | "asking" | "unknown";

/** What is copied, when `answer` says that something is. */
export function copiesIn(answer: CopyAnswer): CopyEstimate | null {
  return typeof answer === "object" && answer.videoCodec !== null ? answer : null;
}

/** Whether everything is copied, but for a few pictures at most: nothing is encoded. */
export function copiesEverything(estimate: CopyEstimate): boolean {
  return estimate.videoCodec !== null && estimate.durationSeconds - estimate.copiedSeconds < NEGLIGIBLE_SECONDS;
}

/** A sentence of the messages, and the lengths it names. */
export interface CopySentence {
  key: MessageKey;
  lengths: { copied: string; total: string };
}

/** What to say under the choice, on or off; `inWords` writes a length as the app does. */
export function copySentenceOf(isOn: boolean, answer: CopyAnswer, inWords: (seconds: number) => string): CopySentence {
  if (!isOn || typeof answer === "string") {
    const key = !isOn ? "export.copy.hint" : answer === "asking" ? "export.copy.looking" : "export.copy.unknown";
    return { key, lengths: { copied: "", total: "" } };
  }
  const lengths = { copied: inWords(answer.copiedSeconds), total: inWords(answer.durationSeconds) };
  if (answer.videoCodec === null) {
    return { key: NOTHING_COPIED[answer.mainReason ?? "edited"], lengths };
  }
  if (copiesEverything(answer)) {
    return { key: "export.copy.all", lengths };
  }
  // "1:00 of 1:00 will be copied" would say nothing of the rest.
  return { key: lengths.copied === lengths.total ? "export.copy.nearlyAll" : "export.copy.part", lengths };
}

/** How heavy the pictures copied are, in megabits per second; `null` when it is not known. */
export function copiedMegabitsPerSecond(estimate: CopyEstimate): number | null {
  return estimate.copiedSizeInBytes === null || estimate.copiedSeconds <= 0
    ? null
    : (8 * estimate.copiedSizeInBytes) / estimate.copiedSeconds / 1_000_000;
}

/**
 * About how many bytes the file weighs, when encoding everything would make one of
 * `encodedBytes`; `null` when the videos do not say how heavy they are. What is encoded
 * beside copies is at least as heavy as they are, not to look worse
 * (`quality_beside_copies`).
 */
export function estimatedBytesWithCopies(estimate: CopyEstimate, encodedBytes: number): number | null {
  if (estimate.videoCodec === null || estimate.durationSeconds <= 0) {
    return encodedBytes;
  }
  if (estimate.copiedSizeInBytes === null || estimate.copiedSeconds <= 0) {
    return null;
  }
  const encodedSeconds = Math.max(0, estimate.durationSeconds - estimate.copiedSeconds);
  const bytesPerSecond = Math.max(
    encodedBytes / estimate.durationSeconds,
    estimate.copiedSizeInBytes / estimate.copiedSeconds,
  );
  return estimate.copiedSizeInBytes + encodedSeconds * bytesPerSecond;
}

/** How much of a finished export was copied, in whole percent: 100 only for all of it. */
export function copiedPercentOf(finished: { copiedFrameCount: number; frameCount: number }): number {
  return finished.frameCount > 0 ? Math.floor((100 * finished.copiedFrameCount) / finished.frameCount) : 0;
}
