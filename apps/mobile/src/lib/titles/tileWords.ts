// What the text sheet's tiles say, and how the ones the back end gives no cycle
// for play (decision record 0155).

import type { TileCycleView } from "$desktop/api/types";
import { TICKS_PER_SECOND } from "$desktop/time/ticks";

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
