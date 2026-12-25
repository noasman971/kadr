// Which moments of a title show what was just chosen for it (decision record
// 0155): the phone's text sheet plays them once on the preview, then stands
// where all the words show, as the computer's Text tab does. Pure functions of
// the title.

import type { ClipView } from "../api/types";
import { snapToFrame, ticksPerFrame, TICKS_PER_SECOND, type FrameRate } from "../time/ticks";

/** What was chosen: how the title appears, disappears, moves meanwhile, or everything (a template). */
export type MotionPart = "start" | "end" | "loop" | "whole";

/** A stretch of the timeline to play, and the moment to stand at afterwards. */
export interface Motion {
  fromTicks: number;
  untilTicks: number;
}

/** How long the whole words are seen beside what moves. */
const WHOLE_WORDS_TICKS = TICKS_PER_SECOND / 2;
/** The least of a loop played. */
const SHORTEST_LOOP_TICKS = 1.5 * TICKS_PER_SECOND;
/** The most of a title played for a template. */
const LONGEST_PLAY_TICKS = 4 * TICKS_PER_SECOND;

/** From when to when all of `title`'s words show: its two animations share a title too short for them. */
function wholeWordsOf(title: ClipView): { startTicks: number; endTicks: number } {
  const entry = title.textAnimations?.entry?.durationTicks ?? 0;
  const exit = title.textAnimations?.exit?.durationTicks ?? 0;
  const shortened = Math.min(1, title.durationTicks / Math.max(1, entry + exit));
  return {
    startTicks: title.startTicks + entry * shortened,
    endTicks: title.startTicks + title.durationTicks - exit * shortened,
  };
}

/** A frame where all of `title`'s words show: `playheadTicks` when they do there. */
export function wholeWordsMoment(title: ClipView, playheadTicks: number, frameRate: FrameRate): number {
  const { startTicks, endTicks } = wholeWordsOf(title);
  if (playheadTicks >= startTicks && playheadTicks < endTicks) {
    return playheadTicks;
  }
  const oneFrame = ticksPerFrame(frameRate);
  const lastFrame = Math.max(title.startTicks, snapToFrame(title.startTicks + title.durationTicks - 1, frameRate));
  return Math.min(snapToFrame(startTicks + oneFrame - 1, frameRate), lastFrame);
}

/** What to play of `title` to show its `part`; `null` when it does not move. */
export function motionOf(title: ClipView, part: MotionPart): Motion | null {
  const animations = title.textAnimations;
  const { startTicks, endTicks } = wholeWordsOf(title);
  const titleEnd = title.startTicks + title.durationTicks;
  switch (part) {
    case "start":
      return animations?.entry
        ? { fromTicks: title.startTicks, untilTicks: Math.min(startTicks + WHOLE_WORDS_TICKS, titleEnd) }
        : null;
    case "end":
      return animations?.exit
        ? { fromTicks: Math.max(endTicks - WHOLE_WORDS_TICKS, title.startTicks), untilTicks: titleEnd }
        : null;
    case "loop":
      return animations?.loop
        ? {
            fromTicks: startTicks,
            untilTicks: Math.min(startTicks + Math.max(SHORTEST_LOOP_TICKS, 2 * animations.loop.periodTicks), titleEnd),
          }
        : null;
    case "whole":
      return animations?.entry || animations?.loop || animations?.exit
        ? { fromTicks: title.startTicks, untilTicks: Math.min(title.startTicks + LONGEST_PLAY_TICKS, titleEnd) }
        : null;
  }
}
