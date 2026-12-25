import { expect, it } from "vitest";

import type { ProjectView, TrackKind } from "../api/types";
import { outlastsTheVideo } from "./endWithVideo";

function viewWith(tracks: Array<[TrackKind, number, number]>): Pick<ProjectView, "tracks"> {
  return {
    tracks: tracks.map(([kind, startTicks, durationTicks]) => ({ kind, clips: [{ startTicks, durationTicks }] })),
  } as unknown as Pick<ProjectView, "tracks">;
}

it("offers to end a sound with the video only when it goes on after it", () => {
  const view = viewWith([
    ["video", 0, 100],
    ["audio", 0, 900],
  ]);
  expect(outlastsTheVideo(view, { startTicks: 50, durationTicks: 51 })).toBe(true);
  expect(outlastsTheVideo(view, { startTicks: 50, durationTicks: 50 })).toBe(false);
  expect(outlastsTheVideo(view, { startTicks: 100, durationTicks: 50 })).toBe(false);
  expect(outlastsTheVideo(viewWith([["audio", 0, 900]]), { startTicks: 0, durationTicks: 900 })).toBe(false);
});
