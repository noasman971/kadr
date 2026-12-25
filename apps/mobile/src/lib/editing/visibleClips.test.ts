import { describe, expect, it } from "vitest";

import type { ClipView } from "$desktop/api/types";
import { TICKS_PER_SECOND } from "$desktop/time/ticks";

import { xOfTicks, type TimelinePlace } from "./touchTimeline";
import { visibleClipsOf } from "./visibleClips";

const WIDTH = 360;

/** A clip from `start` to `end` (seconds); only the fields the search reads. */
function clip(id: number, start: number, end: number): ClipView {
  return { id, startTicks: start * TICKS_PER_SECOND, durationTicks: (end - start) * TICKS_PER_SECOND } as ClipView;
}

/** The timeline with its playhead at `seconds`, 60 pixels to the second: six seconds on the screen. */
function placeAt(seconds: number, pixelsPerSecond = 60): TimelinePlace {
  return { centerX: WIDTH / 2, playheadTicks: seconds * TICKS_PER_SECOND, pixelsPerSecond };
}

const idsOf = (clips: ClipView[]) => clips.map((found) => found.id);

/** What the timeline drew when it looked at every clip. */
function drawnAmongAll(clips: ClipView[], place: TimelinePlace): ClipView[] {
  return clips.filter((found) => {
    const left = xOfTicks(found.startTicks, place);
    const right = xOfTicks(found.startTicks + found.durationTicks, place);
    return right >= 0 && left <= WIDTH;
  });
}

describe("visibleClipsOf", () => {
  it("gives the clips on the screen, the ones partly on it included", () => {
    const clips = [clip(1, 0, 2), clip(2, 2, 6.9), clip(3, 7, 7.5), clip(4, 12.5, 14), clip(5, 14, 20)];
    // From 7 s to 13 s, and a hair more.
    expect(idsOf(visibleClipsOf(clips, placeAt(10), WIDTH))).toEqual([3, 4]);
    expect(idsOf(visibleClipsOf(clips, placeAt(9), WIDTH))).toEqual([2, 3]);
  });

  it("gives a clip larger than the screen, and none in a hole or past the ends", () => {
    const clips = [clip(1, 0, 60), clip(2, 100, 101)];
    expect(idsOf(visibleClipsOf(clips, placeAt(30), WIDTH))).toEqual([1]);
    expect(visibleClipsOf(clips, placeAt(80), WIDTH)).toEqual([]);
    expect(visibleClipsOf(clips, placeAt(200), WIDTH)).toEqual([]);
    expect(visibleClipsOf([], placeAt(0), WIDTH)).toEqual([]);
  });

  it("leaves out none that looking at each would show, and few more, at any place and zoom", () => {
    // Cues of uneven lengths, with holes between some of them.
    const cues = Array.from({ length: 400 }, (_, index) => {
      const start = index * 2.5 + (index % 7) * 0.05;
      return clip(index, start, start + 0.4 + (index % 5) * 0.4);
    });
    for (const zoom of [4, 17.3, 60, 240]) {
      for (let seconds = -3; seconds < 1_010; seconds += 3.37) {
        const place = placeAt(seconds, zoom);
        const drawn = drawnAmongAll(cues, place);
        const visible = visibleClipsOf(cues, place, WIDTH);
        expect(idsOf(drawnAmongAll(visible, place))).toEqual(idsOf(drawn));
        expect(visible.length).toBeLessThanOrEqual(drawn.length + 2);
      }
    }
  });
});
