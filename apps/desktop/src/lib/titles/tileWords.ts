// What both apps' text tiles say, and how the ones the back end gives no cycle
// for play (decision record 0155).

import type { TileCycleView } from "../api/types";
import { TICKS_PER_SECOND } from "../time/ticks";

/** The most letters a line of a tile holds before the words go on several lines. */
const LONGEST_LINE = 9;

/**
 * A template's or a lettering's own name, as its tile writes it: on two or
 * three lines when it is long, so that its letters stay large.
 */
export function tileWords(name: string): string {
  const lines: string[] = [];
  for (const word of name.split(/\s+/)) {
    const last = lines[lines.length - 1];
    if (last !== undefined && `${last} ${word}`.length <= LONGEST_LINE) {
      lines[lines.length - 1] = `${last} ${word}`;
    } else {
      lines.push(word);
    }
  }
  return lines.join("\n");
}

/** The most lines a tile writes of a title's own words. */
const MOST_LINES = 3;

/**
 * A title's own words, as its tiles write them: the first ones only when they
 * are many, or their letters would be too small to say how a template looks.
 */
export function firstTileWords(text: string): string {
  const lines = tileWords(text.trim()).split("\n");
  return lines.length <= MOST_LINES ? lines.join("\n") : `${lines.slice(0, MOST_LINES).join("\n")}\u2026`;
}

const seconds = (count: number): number => Math.round(count * TICKS_PER_SECOND);

/**
 * How the tile of an entry plays: a second to appear, a second whole
 * (`TILE_ANIMATION_DURATION` in `text_library.rs`, `STAY` in `text_tiles.rs`).
 */
export const ENTRY_TILE_CYCLE: TileCycleView = { durationTicks: seconds(2), wholeAtTicks: seconds(1) };
/** An exit's: a second whole, a second to disappear, and `PAUSE`. */
export const EXIT_TILE_CYCLE: TileCycleView = { durationTicks: seconds(2.25), wholeAtTicks: 0 };

/** A loop's: it starts again as soon as it ends. */
export function loopTileCycle(periodTicks: number): TileCycleView {
  return { durationTicks: periodTicks, wholeAtTicks: 0 };
}
