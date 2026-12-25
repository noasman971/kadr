import { describe, expect, it } from "vitest";

import type { ClipView, MediaView, TrackView } from "../api/types";
import { showsVideoWithoutProxy } from "./shownVideos";

const media = (id: number, filePath: string) => ({ id, filePath }) as MediaView;
const clip = (kind: ClipView["kind"], mediaId: number | null, startTicks: number, durationTicks: number) =>
  ({ kind, mediaId, startTicks, durationTicks }) as ClipView;
const track = (...clips: ClipView[]) => ({ clips }) as TrackView;

describe("showsVideoWithoutProxy", () => {
  const view = {
    media: [media(1, "original.mp4"), media(2, "with-proxy.mp4"), media(3, "photo.jpg"), media(4, "music.mp3")],
    tracks: [
      track(clip("video", 2, 0, 10), clip("video", 1, 10, 10), clip("image", 3, 20, 10)),
      track(clip("text", null, 0, 40), clip("audio", 4, 0, 40)),
    ],
  };
  const isSlowAt = (timeTicks: number) => showsVideoWithoutProxy(view, timeTicks, (filePath) => filePath === "with-proxy.mp4");

  it("looks only at the videos shown at that moment", () => {
    expect([0, 9, 10, 19, 20, 35].map(isSlowAt)).toEqual([false, false, true, true, false, false]);
  });
});
