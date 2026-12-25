import { describe, expect, it } from "vitest";

import type { ClipView, MediaView, ProjectView, TrackView } from "../api/types";
import { clipsById, findClip } from "../timeline/clipIndex";
import { holdsSameValues, reusingUnchangedParts } from "./viewReuse";

/** The parts of a clip these tests change, with a nested list as real clips have. */
function clip(id: number, trackId: number): ClipView {
  return {
    id,
    trackId,
    name: `clip ${id}`,
    startTicks: id * 100,
    durationTicks: 100,
    volume: { value: 1, keyframes: [{ offsetTicks: 0, value: 1, interpolation: "linear" }] },
    beats: null,
    trackedBlurs: [],
  } as unknown as ClipView;
}

function track(id: number, clipIds: number[]): TrackView {
  return {
    id,
    kind: "video",
    name: `Video ${id}`,
    isMuted: false,
    hasSound: true,
    isHidden: false,
    subtitleStyle: null,
    clips: clipIds.map((clipId) => clip(clipId, id)),
  };
}

function projectView(revision: number, openingIdentity = 1): ProjectView {
  return {
    openingIdentity,
    revision,
    name: "Interview",
    filePath: "C:/Kadr/Interview.kadr",
    saveFailure: null,
    settings: { canvasWidth: 1920, canvasHeight: 1080 },
    adoptsFirstVideoFormat: false,
    durationTicks: 1000,
    media: [
      { id: 1, name: "one.mp4", isMissing: false },
      { id: 2, name: "two.mp4", isMissing: false },
    ] as unknown as MediaView[],
    tracks: [track(1, [1, 2, 3]), track(2, [4, 5])],
    undoLabel: null,
    redoLabel: null,
  } as ProjectView;
}

/** The view an answer brings: the same values, in objects of its own. */
function nextView(change: (view: ProjectView) => void): ProjectView {
  const view = projectView(2);
  change(view);
  return view;
}

describe("keeping what an edit did not change", () => {
  it("keeps every clip, track and media when nothing changed but the revision", () => {
    const before = projectView(1);
    const shown = reusingUnchangedParts(before, projectView(2));
    expect(shown.revision).toBe(2);
    expect(shown.media).toBe(before.media);
    expect(shown.tracks).toBe(before.tracks);
  });

  it("replaces the changed clip only, and the lists that hold it", () => {
    const before = projectView(1);
    const next = nextView((view) => (view.tracks[0]!.clips[1]!.volume.keyframes[0]!.value = 0.5));
    const shown = reusingUnchangedParts(before, next);
    expect(shown.tracks[0]!.clips[1]).toBe(next.tracks[0]!.clips[1]);
    expect(shown.tracks[0]!.clips[0]).toBe(before.tracks[0]!.clips[0]);
    expect(shown.tracks[0]!.clips[2]).toBe(before.tracks[0]!.clips[2]);
    expect(shown.tracks[0]).not.toBe(before.tracks[0]);
    expect(shown.tracks[1]).toBe(before.tracks[1]);
  });

  it("keeps a track's clips when only the track changed", () => {
    const before = projectView(1);
    const shown = reusingUnchangedParts(before, nextView((view) => (view.tracks[0]!.isMuted = true)));
    expect(shown.tracks[0]!.isMuted).toBe(true);
    expect(shown.tracks[0]!.clips).toBe(before.tracks[0]!.clips);
  });

  it("shows exactly the view received, whatever changed, and changes neither view", () => {
    const changes: Array<(view: ProjectView) => void> = [
      (view) => view.tracks[0]!.clips.splice(1, 1),
      (view) => view.tracks[0]!.clips.unshift(clip(9, 1)),
      (view) => view.tracks[0]!.clips.reverse(),
      (view) => view.tracks[1]!.clips.push(...view.tracks[0]!.clips.splice(0, 1)),
      (view) => view.tracks.reverse(),
      (view) => view.tracks.pop(),
      (view) => view.tracks.push(track(3, [])),
      (view) => view.media.pop(),
      (view) => (view.media[0]!.isMissing = true),
      (view) => (view.tracks[0]!.clips[0]!.volume.keyframes = []),
      (view) => (view.tracks[0]!.clips[0]!.beats = { tempoBpm: 120, beatTicks: [1, 2], strengths: [1, 1] } as never),
      (view) => (view.name = "Another name"),
      () => undefined,
    ];
    let shown = projectView(1);
    for (const change of changes) {
      const next = nextView(change);
      const received = structuredClone(next);
      const shownBefore = structuredClone(shown);
      const previous = shown;
      shown = reusingUnchangedParts(previous, next);
      expect(shown).toEqual(received);
      expect(next).toEqual(received);
      expect(previous).toEqual(shownBefore);
    }
  });

  it("shares nothing between two openings, where the same id is another clip", () => {
    const next = projectView(1, 2);
    expect(reusingUnchangedParts(projectView(1), next)).toBe(next);
    expect(reusingUnchangedParts(null, next)).toBe(next);
  });

  it("tells values apart that look alike", () => {
    expect(holdsSameValues({ a: null }, { a: undefined })).toBe(false);
    expect(holdsSameValues({ a: undefined }, { b: undefined })).toBe(false);
    expect(holdsSameValues([], {})).toBe(false);
    expect(holdsSameValues({}, [])).toBe(false);
    expect(holdsSameValues([1, 2], [1])).toBe(false);
    expect(holdsSameValues(0, null)).toBe(false);
    expect(holdsSameValues({ a: [1, { b: "x" }] }, { a: [1, { b: "x" }] })).toBe(true);
  });
});

describe("clips by id", () => {
  it("finds a clip of any track, and none that is gone", () => {
    const view = projectView(1);
    expect(findClip(view, 5)).toBe(view.tracks[1]!.clips[1]);
    expect(findClip(view, 6)).toBeUndefined();
  });

  it("lists a view's clips once, and another view's on their own", () => {
    const view = projectView(1);
    expect(clipsById(view)).toBe(clipsById(view));
    const later = nextView((next) => next.tracks[1]!.clips.pop());
    expect(findClip(later, 5)).toBeUndefined();
    expect(findClip(view, 5)).toBeDefined();
  });
});
