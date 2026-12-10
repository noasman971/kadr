import { describe, expect, it } from "vitest";

import type { ClipView, MediaView } from "../api/types";
import { canReplaceMediaOf, replacementMediaFor, replacementRefusal } from "./replaceMedia";

function media(id: number, kind: MediaView["kind"], overrides: Partial<MediaView> = {}): MediaView {
  return {
    id,
    name: `file ${id}`,
    filePath: `C:/files/${id}`,
    kind,
    durationTicks: kind === "image" ? null : 1000,
    width: kind === "audio" ? null : 1920,
    height: kind === "audio" ? null : 1080,
    hasPicture: kind !== "audio",
    hasSound: kind !== "image",
    useCount: 0,
    isMissing: false,
    ...overrides,
  };
}

function clipOf(kind: ClipView["kind"], mediaId: number | null): ClipView {
  return { id: 7, kind, mediaId } as ClipView;
}

describe("replacing a clip's media", () => {
  const library = [
    media(1, "video"),
    media(2, "video", { hasSound: false }),
    media(3, "image"),
    media(4, "audio"),
    media(5, "video", { isMissing: true }),
  ];

  it("offers pictures to a picture clip, never its own file or a missing one", () => {
    expect(replacementMediaFor(clipOf("video", 1), library).map((file) => file.id)).toEqual([2, 3]);
    expect(replacementMediaFor(clipOf("image", 3), library).map((file) => file.id)).toEqual([1, 2]);
  });

  it("offers sound to a sound clip, videos with sound included", () => {
    expect(replacementMediaFor(clipOf("audio", 4), library).map((file) => file.id)).toEqual([1]);
  });

  it("says why a file cannot replace it", () => {
    expect(replacementRefusal(clipOf("video", 1), library[0]!)).toBe("timeline.refused.sameMedia");
    expect(replacementRefusal(clipOf("audio", 4), library[2]!)).toBe("timeline.refused.needsAudioTrack");
    expect(replacementRefusal(clipOf("video", 1), library[3]!)).toBe("timeline.refused.needsVideoTrack");
    expect(replacementRefusal(clipOf("text", null), library[0]!)).toBe("timeline.refused.noMediaToReplace");
  });

  it("leaves titles, subtitles and freeze frames alone", () => {
    expect(canReplaceMediaOf(clipOf("text", null))).toBe(false);
    expect(canReplaceMediaOf(clipOf("subtitle", null))).toBe(false);
    expect(canReplaceMediaOf(clipOf("freezeFrame", 1))).toBe(false);
  });
});
