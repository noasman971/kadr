// The thumbnails the touch timeline draws (decision record 0049), made by the
// back end's thumbnail thread and kept as pictures ready to draw. Asking for
// one not made yet starts making it and answers nothing: the timeline draws
// its clip's colour there, and is told to draw again when it arrives.
//
// A thumbnail can fail for a while only: a phone lends few video decoders, and
// refuses one more while an export or the proxies use them. It is asked again
// after a moment, then less and less often, while it is still in sight.
//
// The back end drops the first ones asked (`superseded`) when many are waiting:
// on a timeline sliding fast, they are out of sight by then. One still in sight
// is asked again as soon as it is drawn, which the arrival of the ones asked
// after it sees to.

import { isCommandError } from "$desktop/api/types";

/** Thumbnails kept: about 100 KB each on a phone's screen, a few tens of megabytes in all. */
export const MAXIMUM_CACHED_THUMBNAILS = 300;
/** How long a thumbnail that failed waits before it is asked again, doubled at each failure… */
export const FIRST_RETRY_MILLISECONDS = 2_000;
/** …up to this long: the file of a clip may never come back. */
export const LONGEST_RETRY_MILLISECONDS = 60_000;

/** What the cache needs from the page (tests give fakes). */
export interface ThumbnailSource<Picture> {
  /** Makes the thumbnail `request` describes. */
  fetchThumbnail(request: ThumbnailRequest): Promise<Picture>;
  /** Hears that a thumbnail arrived, or that one that failed can be asked again: the timeline draws again. */
  onArrived(): void;
  /** Hears that the cache gives up a picture, never to answer it again: its memory can be freed. */
  onForgotten?(picture: Picture): void;
}

/** One thumbnail. */
export interface ThumbnailRequest {
  mediaId: number;
  /** The media's file: what the picture shows, whatever the media's number. */
  filePath: string;
  sourceTimeTicks: number;
  maxWidth: number;
  maxHeight: number;
}

/**
 * A thumbnail made, or on its way: being made, failed and waiting for its next
 * try, or due for it the next time it is drawn. `failureCount` counts the
 * tries that failed in a row.
 */
type Entry<Picture> = { state: "made"; picture: Picture } | { state: "making" | "failed" | "due"; failureCount: number };

/** How long to wait after `failureCount` tries failed in a row. */
export function retryDelayAfter(failureCount: number): number {
  return Math.min(LONGEST_RETRY_MILLISECONDS, FIRST_RETRY_MILLISECONDS * 2 ** (failureCount - 1));
}

export class ThumbnailCache<Picture> {
  /** The most recently used last. */
  private readonly entries = new Map<string, Entry<Picture>>();
  /** Counts the clears: answers asked before the last one are dropped. */
  private generation = 0;

  constructor(private readonly source: ThumbnailSource<Picture>) {}

  /** The thumbnail if it is made; otherwise starts making it (once) and answers `undefined`. */
  thumbnailFor(request: ThumbnailRequest): Picture | undefined {
    const key = `${request.filePath}|${Math.round(request.sourceTimeTicks)}|${request.maxWidth}x${request.maxHeight}`;
    const entry = this.entries.get(key);
    if (entry === undefined || entry.state === "due") {
      this.make(key, request, entry?.failureCount ?? 0);
      return undefined;
    }
    this.keep(key, entry);
    return entry.state === "made" ? entry.picture : undefined;
  }

  /**
   * Forgets every thumbnail, and the answers still to come: another project
   * is open, whose media numbers name other files, or the timeline is gone.
   */
  clear(): void {
    const forgotten = [...this.entries.values()];
    this.entries.clear();
    this.generation += 1;
    forgotten.forEach((entry) => this.giveUp(entry));
  }

  /** How many thumbnails are kept, made or failed. */
  get size(): number {
    return this.entries.size;
  }

  private make(key: string, request: ThumbnailRequest, failureCount: number): void {
    const making: Entry<Picture> = { state: "making", failureCount };
    this.keep(key, making);
    const generation = this.generation;
    this.source.fetchThumbnail(request).then(
      (picture) => {
        if (generation !== this.generation) {
          this.source.onForgotten?.(picture);
          return;
        }
        this.keep(key, { state: "made", picture });
        this.source.onArrived();
      },
      (error: unknown) => {
        if (generation !== this.generation) {
          return;
        }
        if (!(isCommandError(error) && error.code === "superseded")) {
          this.retryLater(key, failureCount + 1);
        } else if (this.entries.get(key) === making) {
          this.entries.delete(key);
        }
      },
    );
  }

  /** Has the thumbnail asked again after a while, if it is still drawn then. */
  private retryLater(key: string, failureCount: number): void {
    const failed: Entry<Picture> = { state: "failed", failureCount };
    this.keep(key, failed);
    setTimeout(() => {
      // Not once it was forgotten, by a clear or for want of room.
      if (this.entries.get(key) === failed) {
        this.entries.set(key, { state: "due", failureCount });
        this.source.onArrived();
      }
    }, retryDelayAfter(failureCount));
  }

  /** Keeps `entry` as the most recently used, in the place of the one `key` had; the oldest go past the limit. */
  private keep(key: string, entry: Entry<Picture>): void {
    const before = this.entries.get(key);
    this.entries.delete(key);
    this.entries.set(key, entry);
    if (before && before !== entry) {
      this.giveUp(before);
    }
    while (this.entries.size > MAXIMUM_CACHED_THUMBNAILS) {
      const oldest = this.entries.entries().next().value;
      if (oldest === undefined) {
        return;
      }
      this.entries.delete(oldest[0]);
      this.giveUp(oldest[1]);
    }
  }

  private giveUp(entry: Entry<Picture>): void {
    if (entry.state === "made") {
      this.source.onForgotten?.(entry.picture);
    }
  }
}
