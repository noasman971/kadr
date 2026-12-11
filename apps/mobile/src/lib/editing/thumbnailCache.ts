// The thumbnails the touch timeline draws (decision record 0049), made by the
// back end's thumbnail thread and kept as pictures ready to draw. Asking for
// one not made yet starts making it and answers nothing: the timeline draws
// its clip's colour there, and is told to draw again when it arrives.

/** Thumbnails kept: about 100 KB each on a phone's screen, a few tens of megabytes in all. */
export const MAXIMUM_CACHED_THUMBNAILS = 300;

/** What the cache needs from the page (tests give fakes). */
export interface ThumbnailSource<Picture> {
  /** Makes the thumbnail `request` describes. */
  fetchThumbnail(request: ThumbnailRequest): Promise<Picture>;
  /** Hears that a thumbnail arrived: the timeline draws again. */
  onArrived(): void;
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

/** A thumbnail being made, or one that could not be (its file cannot be read there). */
type Waiting = "making" | "failed";

export class ThumbnailCache<Picture> {
  /** The most recently used last. */
  private readonly entries = new Map<string, Picture | Waiting>();
  /** Counts the clears: answers asked before the last one are dropped. */
  private generation = 0;

  constructor(private readonly source: ThumbnailSource<Picture>) {}

  /** The thumbnail if it is made; otherwise starts making it (once) and answers `undefined`. */
  thumbnailFor(request: ThumbnailRequest): Picture | undefined {
    const key = `${request.filePath}|${Math.round(request.sourceTimeTicks)}|${request.maxWidth}x${request.maxHeight}`;
    const entry = this.entries.get(key);
    if (entry !== undefined) {
      this.entries.delete(key);
      this.entries.set(key, entry);
      return entry === "making" || entry === "failed" ? undefined : entry;
    }
    this.entries.set(key, "making");
    this.forgetTheOldest();
    const generation = this.generation;
    this.source.fetchThumbnail(request).then(
      (picture) => {
        if (generation === this.generation) {
          this.entries.set(key, picture);
          this.forgetTheOldest();
          this.source.onArrived();
        }
      },
      () => {
        // Not asked again until the next clear (another project, say).
        if (generation === this.generation) {
          this.entries.set(key, "failed");
        }
      },
    );
    return undefined;
  }

  /**
   * Forgets every thumbnail, and the answers still to come: another project
   * is open, whose media numbers name other files.
   */
  clear(): void {
    this.entries.clear();
    this.generation += 1;
  }

  /** How many thumbnails are kept, made or failed. */
  get size(): number {
    return this.entries.size;
  }

  private forgetTheOldest(): void {
    while (this.entries.size > MAXIMUM_CACHED_THUMBNAILS) {
      const oldest = this.entries.keys().next().value;
      if (oldest === undefined) {
        return;
      }
      this.entries.delete(oldest);
    }
  }
}
