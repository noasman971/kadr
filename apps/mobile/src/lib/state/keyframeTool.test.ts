// The phone's keyframes (phase 9r, decision record 0144): what the diamond,
// the arrows and the curve sheet ask of the back end, and which keyframe is
// "under the playhead" when a clip does not start on a frame.

import { beforeEach, describe, expect, it, vi } from "vitest";

import type { ClipValueName, ClipView, EditRequest, KeyframeCurve, ProjectView, TrackView } from "$desktop/api/types";

import {
  KeyframeTool,
  PICTURE_VALUES,
  SOUND_VALUES,
  keyedSelectionOf,
  keyframePlaceOf,
  keyframeUnder,
  movedOntoKeyframe,
  sharedCurveAt,
  type KeyedTarget,
} from "./keyframeTool.svelte";

const SECOND = 705_600_000;
const FRAME = SECOND / 30;
const LINEAR: KeyframeCurve = { type: "linear" };

type Keyed = Partial<Record<ClipValueName, Array<[offsetTicks: number, value: number, curve?: KeyframeCurve]>>>;

/** A clip whose values are 0 except for the keyframes of `keyed`. */
function clipWith(id: number, kind: string, keyed: Keyed = {}, startTicks = 0): ClipView {
  const values = Object.fromEntries(
    [...PICTURE_VALUES, ...SOUND_VALUES].map((name) => [
      name,
      {
        value: 0,
        keyframes: (keyed[name] ?? []).map(([offsetTicks, value, curve]) => ({ offsetTicks, value, curve: curve ?? LINEAR })),
      },
    ]),
  );
  return { id, trackId: 1, kind, name: "clip", startTicks, durationTicks: 4 * SECOND, ...values } as unknown as ClipView;
}

function projectWith(clips: ClipView[], sounds: ClipView[] = [], openingIdentity = 7): ProjectView {
  const track = (id: number, kind: string, its: ClipView[]) => ({ id, kind, name: kind, isMuted: false, hasSound: true, clips: its });
  return {
    openingIdentity,
    revision: 1,
    settings: { canvasWidth: 1080, canvasHeight: 1920, frameRateNumerator: 30, frameRateDenominator: 1 },
    durationTicks: 10 * SECOND,
    media: [],
    tracks: [track(1, "video", clips), track(2, "audio", sounds)] as unknown as TrackView[],
  } as unknown as ProjectView;
}

/** The editor around the tool: what it asked, and where the playhead is. */
class Host {
  view: ProjectView | null;
  playheadTicks = 0;
  selectedClipId: number | null = 3;
  pause = vi.fn();
  edit = vi.fn<(request: EditRequest, opening: number | null) => Promise<number[]>>().mockResolvedValue([]);

  constructor(view: ProjectView) {
    this.view = view;
  }

  /** As the editor's: down to the frame the time falls in. */
  seek(ticks: number): void {
    this.playheadTicks = Math.floor(ticks / FRAME + 1e-9) * FRAME;
  }
}

describe("the keyframe under the playhead", () => {
  it("is the closest one less than a frame away, never the next frame's", () => {
    expect(keyframeUnder([0, SECOND], SECOND, FRAME)).toBe(SECOND);
    expect(keyframeUnder([SECOND + FRAME * 0.4], SECOND, FRAME)).toBe(SECOND + FRAME * 0.4);
    expect(keyframeUnder([SECOND + FRAME], SECOND, FRAME)).toBeNull();
    expect(keyframeUnder([SECOND - FRAME * 0.7, SECOND + FRAME * 0.3], SECOND, FRAME)).toBe(SECOND + FRAME * 0.3);
    expect(keyframeUnder([], SECOND, FRAME)).toBeNull();
  });

  it("gives the keyframes around it, and the stretch whose curve is shown", () => {
    const clip = clipWith(3, "video", { scale: [[0, 1], [SECOND, 2]], opacity: [[2 * SECOND, 1]] });
    const target: KeyedTarget = { clip, values: PICTURE_VALUES };
    expect(keyframePlaceOf(target, SECOND, FRAME)).toEqual({
      isOnClip: true,
      here: SECOND,
      previous: 0,
      next: 2 * SECOND,
      stretchStart: SECOND,
    });
    // Between two keyframes, the curve is the one that leaves the first.
    expect(keyframePlaceOf(target, 1.5 * SECOND, FRAME)).toMatchObject({ here: null, stretchStart: SECOND });
    // The last keyframe leads nowhere, and off the clip nothing can be keyed.
    expect(keyframePlaceOf(target, 2 * SECOND, FRAME)).toMatchObject({ here: 2 * SECOND, next: null, stretchStart: null });
    expect(keyframePlaceOf(target, 5 * SECOND, FRAME)).toMatchObject({ isOnClip: false, here: null, previous: 2 * SECOND });
  });
});

describe("what the diamond keys", () => {
  it("is a clip's picture, or a sound's volume, and nothing without a selection", () => {
    const view = projectWith([clipWith(3, "video")], [clipWith(9, "audio")]);
    expect(keyedSelectionOf(view, 3)?.values).toEqual(PICTURE_VALUES);
    expect(keyedSelectionOf(view, 9)?.values).toEqual(SOUND_VALUES);
    expect(keyedSelectionOf(view, 12)).toBeNull();
    expect(keyedSelectionOf(view, null)).toBeNull();
  });

  it("is the picture of a video or a photo over the main one too", () => {
    const view = projectWith([clipWith(3, "video")], []);
    view.tracks.unshift({ id: 9, kind: "video", clips: [clipWith(5, "image")] } as unknown as (typeof view.tracks)[number]);
    expect(keyedSelectionOf(view, 5)).toMatchObject({ clip: { id: 5 }, values: PICTURE_VALUES });
  });
});

describe("the keyframe tool", () => {
  let host: Host;
  let tool: KeyframeTool;

  function show(clip: ClipView): KeyedTarget {
    host.view = projectWith([clip]);
    return { clip, values: PICTURE_VALUES };
  }

  beforeEach(() => {
    host = new Host(projectWith([clipWith(3, "video")]));
    tool = new KeyframeTool(host);
  });

  it("adds a keyframe of every picture value at the playhead, and removes only those there", async () => {
    host.playheadTicks = SECOND;
    await tool.toggle(show(clipWith(3, "video")));
    expect(host.edit).toHaveBeenLastCalledWith(
      { type: "addKeyframes", clipId: 3, values: [...PICTURE_VALUES], timeTicks: SECOND },
      7,
    );

    await tool.toggle(show(clipWith(3, "video", { scale: [[SECOND, 2]], opacity: [[0, 1]] })));
    expect(host.edit).toHaveBeenLastCalledWith(
      { type: "removeKeyframe", clipId: 3, values: ["scale"], offsetTicks: SECOND },
      7,
    );
  });

  it("does nothing with the playhead off the clip", async () => {
    host.playheadTicks = 6 * SECOND;
    await tool.toggle(show(clipWith(3, "video")));
    expect(host.edit).not.toHaveBeenCalled();
  });

  it("removes the keyframe it jumped to when the clip starts between two frames", async () => {
    const start = SECOND + Math.round(FRAME * 0.4);
    const target = show(clipWith(3, "video", { scale: [[0, 1], [SECOND, 2]] }, start));
    host.playheadTicks = 3 * SECOND;
    tool.goToPrevious(target);
    expect(tool.placeOf(target).here).toBe(SECOND);
    // The first one is on the clip's first frame, never on the frame before the clip.
    tool.goToPrevious(target);
    expect(host.playheadTicks).toBe(SECOND + FRAME);
    expect(tool.placeOf(target)).toMatchObject({ isOnClip: true, here: 0, previous: null });
    await tool.toggle(target);
    expect(host.edit).toHaveBeenLastCalledWith(
      { type: "removeKeyframe", clipId: 3, values: ["scale"], offsetTicks: 0 },
      7,
    );
    tool.goToNext(target);
    expect(tool.placeOf(target).here).toBe(SECOND);
  });

  it("changes the curve of the stretch the sheet was opened on, once per choice", async () => {
    const target = show(clipWith(3, "video", { scale: [[0, 1], [SECOND, 2]], opacity: [[0, 1], [SECOND, 0]] }));
    host.playheadTicks = 0.5 * SECOND;
    tool.openCurve(target);
    host.playheadTicks = 3 * SECOND;
    await tool.setCurve("easeOut");
    expect(host.edit).toHaveBeenLastCalledWith(
      { type: "setKeyframesCurve", clipId: 3, values: ["scale", "opacity"], offsetTicks: 0, curve: { type: "easeOut" } },
      7,
    );
    host.edit.mockClear();
    await tool.setCurve("linear");
    expect(host.edit).not.toHaveBeenCalled();
  });

  it("closes the curve sheet when its keyframes are gone or another project opened", () => {
    const keyed = clipWith(3, "video", { scale: [[0, 1], [SECOND, 2]] });
    tool.openCurve(show(keyed));
    tool.viewChanged();
    expect(tool.curveSheet).not.toBeNull();
    host.view = projectWith([clipWith(3, "video")]);
    tool.viewChanged();
    expect(tool.curveSheet).toBeNull();

    tool.openCurve(show(keyed));
    host.view = projectWith([keyed], [], 8);
    tool.viewChanged();
    expect(tool.curveSheet).toBeNull();
  });

  it("opens no curve sheet from the last keyframe on", () => {
    const target = show(clipWith(3, "video", { scale: [[0, 1], [SECOND, 2]] }));
    host.playheadTicks = SECOND;
    tool.openCurve(target);
    expect(tool.curveSheet).toBeNull();
  });
});

describe("the curve shown", () => {
  it("is the one the keyframes share, and none when they differ or it was drawn by hand", () => {
    const easeIn: KeyframeCurve = { type: "easeIn" };
    const drawn: KeyframeCurve = { type: "bezier", x1: 0.2, y1: 0, x2: 0, y2: 1 };
    const same = clipWith(3, "video", { scale: [[0, 1, easeIn]], opacity: [[0, 1, easeIn]] });
    expect(sharedCurveAt(same, PICTURE_VALUES, 0)).toBe("easeIn");
    const different = clipWith(3, "video", { scale: [[0, 1, easeIn]], opacity: [[0, 1]] });
    expect(sharedCurveAt(different, PICTURE_VALUES, 0)).toBeNull();
    expect(sharedCurveAt(clipWith(3, "video", { scale: [[0, 1, drawn]] }), PICTURE_VALUES, 0)).toBeNull();
  });
});

describe("a value changed at the playhead", () => {
  const beside = SECOND + Math.round(FRAME * 0.4);
  const view = projectWith([clipWith(3, "video", { volume: [[beside, 1]] })]);
  const volumeAt = (timeTicks?: number): EditRequest => ({ type: "setClipValue", clipId: 3, value: "volume", amount: 0.5, timeTicks });

  it("changes the keyframe under it rather than adding one beside it", () => {
    expect(movedOntoKeyframe(volumeAt(SECOND), view)).toEqual(volumeAt(beside));
  });

  it("stays at the playhead when the value has no keyframe there", () => {
    expect(movedOntoKeyframe(volumeAt(2 * SECOND), view)).toEqual(volumeAt(2 * SECOND));
    const scale: EditRequest = {
      type: "setClipValues",
      clipId: 3,
      changes: [{ value: "scale", amount: 2 }],
      timeTicks: SECOND,
    };
    expect(movedOntoKeyframe(scale, view)).toEqual(scale);
    expect(movedOntoKeyframe(volumeAt(), view)).toEqual(volumeAt());
  });
});
