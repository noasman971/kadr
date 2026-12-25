// Which clips of a lane are on the screen, found without looking at the others: an
// hour of automatic subtitles is hundreds of cues, and the timeline is drawn again at
// each movement of the finger. Pure functions, tested without a screen.

import type { ClipView } from "$desktop/api/types";

import { ticksAtX, type TimelinePlace } from "./touchTimeline";

/**
 * Seen on each side of the screen, in CSS pixels: the exact limits are the drawing's,
 * and no rounding here may leave out a clip it would show.
 */
const MARGIN_IN_PIXELS = 2;

/**
 * The clips of `clips` that a timeline `width` CSS pixels wide at `place` may show, in
 * their order. `clips` are a track's: in time order, none over another.
 */
export function visibleClipsOf(clips: ClipView[], place: TimelinePlace, width: number): ClipView[] {
  const fromTicks = ticksAtX(-MARGIN_IN_PIXELS, place);
  const toTicks = ticksAtX(width + MARGIN_IN_PIXELS, place);
  const first = firstIndexWhere(clips, (clip) => clip.startTicks + clip.durationTicks >= fromTicks);
  const afterLast = firstIndexWhere(clips, (clip) => clip.startTicks > toTicks);
  return clips.slice(first, afterLast);
}

/** The first clip `isPast` says yes to (it then does for all the later ones), or how many there are. */
function firstIndexWhere(clips: ClipView[], isPast: (clip: ClipView) => boolean): number {
  let low = 0;
  let high = clips.length;
  while (low < high) {
    const middle = Math.floor((low + high) / 2);
    const clip = clips[middle];
    if (clip && isPast(clip)) {
      high = middle;
    } else {
      low = middle + 1;
    }
  }
  return low;
}
