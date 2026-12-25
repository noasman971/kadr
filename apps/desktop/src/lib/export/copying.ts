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
  otherKind: "export.copy.none.video",
  video: "export.copy.none.video",
};

/** Less than this is not worth telling apart from the whole: a few pictures at a cut. */
const NEGLIGIBLE_SECONDS = 0.05;

/** A sentence of the messages, and the lengths it names. */
export interface CopySentence {
  key: MessageKey;
  copiedSeconds: number;
  durationSeconds: number;
}

/** What to say of `estimate`. */
export function copySentenceOf(estimate: CopyEstimate): CopySentence {
  const { copiedSeconds, durationSeconds } = estimate;
  const key =
    estimate.videoCodec === null
      ? NOTHING_COPIED[estimate.mainReason ?? "edited"]
      : durationSeconds - copiedSeconds < NEGLIGIBLE_SECONDS
        ? "export.copy.all"
        : "export.copy.part";
  return { key, copiedSeconds, durationSeconds };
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
