import { describe, expect, it } from "vitest";

import type { TrackView } from "../api/types";
import { englishMessages } from "../i18n/messages.en";
import { frenchMessages } from "../i18n/messages.fr";
import {
  findModel,
  modelLabelKey,
  replaceableSubtitleTracks,
  stageMessageKey,
  timelineHasSound,
} from "./transcription";

function track(id: number, kind: TrackView["kind"], clipKinds: string[], isMuted = false): TrackView {
  return {
    id,
    kind,
    name: `Track ${id}`,
    isMuted,
    isHidden: false,
    subtitleStyle: null,
    clips: clipKinds.map((clipKind) => ({ kind: clipKind })),
  } as unknown as TrackView;
}

describe("the automatic-subtitles dialog", () => {
  it("offers to replace the cues of subtitle tracks only", () => {
    const tracks = [track(1, "subtitle", []), track(2, "video", ["video"]), track(3, "subtitle", ["subtitle"])];
    expect(replaceableSubtitleTracks(tracks).map((candidate) => candidate.id)).toEqual([1, 3]);
  });

  it("needs a video or a sound on a track that is not muted", () => {
    expect(timelineHasSound([track(1, "video", ["image", "text"])])).toBe(false);
    expect(timelineHasSound([track(1, "audio", ["audio"], true)])).toBe(false);
    expect(timelineHasSound([track(1, "video", ["image"]), track(2, "video", ["video"])])).toBe(true);
    expect(timelineHasSound([track(1, "audio", ["audio"])])).toBe(true);
  });

  it("finds a model by name", () => {
    const models = [
      { name: "fast" as const, sizeInMegabytes: 60, isDownloaded: true },
      { name: "balanced" as const, sizeInMegabytes: 190, isDownloaded: false },
    ];
    expect(findModel(models, "balanced")?.sizeInMegabytes).toBe(190);
    expect(findModel(models, "accurate")).toBeUndefined();
  });

  it("has a sentence for every stage and model, in both languages", () => {
    const keys = [
      stageMessageKey("downloadingModel"),
      stageMessageKey("loadingModel"),
      stageMessageKey("mixingSound"),
      stageMessageKey("recognisingSpeech"),
      modelLabelKey("fast"),
      modelLabelKey("balanced"),
      modelLabelKey("accurate"),
    ];
    for (const key of keys) {
      expect(englishMessages[key]).toBeTruthy();
      expect(frenchMessages[key]).toBeTruthy();
    }
  });
});
