// The Text tab's one tile player, on the computer's back end: what it drew is
// kept from one opening of the tab to the next.

import { backend } from "../api/backend";
import { TilePlayer } from "./tilePlayer";

export const textTiles = new TilePlayer({
  ask: (requests) => backend.textTiles(requests),
  now: () => performance.now(),
  wait: (milliseconds) => new Promise((resolve) => setTimeout(resolve, milliseconds)),
  // Someone who asked for less motion gets still tiles, which move under the
  // pointer (`TextTile.svelte`).
  moves: () => true,
});
