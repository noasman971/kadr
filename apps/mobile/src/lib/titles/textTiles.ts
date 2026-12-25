// The text sheet's one tile player, on the phone's back end: what it drew is
// kept from one sheet to the next.

import { TilePlayer } from "$desktop/titles/tilePlayer";

import { getTextTiles } from "../api/textBackend";

export const textTiles = new TilePlayer({
  ask: getTextTiles,
  now: () => performance.now(),
  wait: (milliseconds) => new Promise((resolve) => setTimeout(resolve, milliseconds)),
  moves: () => !window.matchMedia("(prefers-reduced-motion: reduce)").matches,
});
