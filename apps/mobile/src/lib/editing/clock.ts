// Times as the transport row shows them (decision record 0147): minutes and
// seconds, hours only when there are some.

import { TICKS_PER_SECOND } from "$desktop/time/ticks";

/** `ticks` as `0:07`, `12:40` or `1:02:03`, the second under way not counted. */
export function clockOf(ticks: number): string {
  const seconds = Math.max(0, Math.floor(ticks / TICKS_PER_SECOND));
  const hours = Math.floor(seconds / 3600);
  const minutes = Math.floor((seconds % 3600) / 60);
  const padded = (value: number) => String(value).padStart(2, "0");
  return hours > 0 ? `${hours}:${padded(minutes)}:${padded(seconds % 60)}` : `${minutes}:${padded(seconds % 60)}`;
}
