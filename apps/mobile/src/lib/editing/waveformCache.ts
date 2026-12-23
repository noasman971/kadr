// The waveforms the touch timeline draws on its sound lanes, asked once per
// file while a project is open (the back end keeps them between projects).
// Asking for one not made yet starts making it and answers `null`: the
// timeline draws the sound's block alone, and draws again when it arrives.
// One that failed is asked again later, as the thumbnails are.

import type { Waveform } from "$desktop/api/binaryMessages";

import { retryDelayAfter } from "./thumbnailCache";

/** What the cache needs from the page (tests give fakes). */
export interface WaveformSource {
  fetchWaveform(mediaId: number): Promise<Waveform>;
  /** Hears that a waveform arrived, or that one that failed can be asked again: the timeline draws again. */
  onArrived(): void;
}

export class WaveformCache {
  /** By file; `null` while it is made, or while one that failed waits for its next try. */
  private readonly entries = new Map<string, Waveform | null>();
  /** By file, the tries that failed in a row. */
  private readonly failureCounts = new Map<string, number>();
  /** Counts the clears: answers asked before the last one are dropped. */
  private generation = 0;

  constructor(private readonly source: WaveformSource) {}

  /** The waveform of media `mediaId`, whose file is `filePath`, once made. */
  waveformFor(mediaId: number, filePath: string): Waveform | null {
    const kept = this.entries.get(filePath);
    if (kept !== undefined) {
      return kept;
    }
    this.entries.set(filePath, null);
    const generation = this.generation;
    this.source.fetchWaveform(mediaId).then(
      (waveform) => {
        if (generation === this.generation) {
          this.entries.set(filePath, waveform);
          this.source.onArrived();
        }
      },
      () => {
        if (generation === this.generation) {
          this.retryLater(filePath);
        }
      },
    );
    return null;
  }

  /** Has the waveform asked again after a while, if its sound is still drawn then. */
  private retryLater(filePath: string): void {
    const failureCount = (this.failureCounts.get(filePath) ?? 0) + 1;
    this.failureCounts.set(filePath, failureCount);
    const generation = this.generation;
    setTimeout(() => {
      if (generation === this.generation) {
        this.entries.delete(filePath);
        this.source.onArrived();
      }
    }, retryDelayAfter(failureCount));
  }

  /** Forgets everything, answers still to come included: another project is open, whose media numbers name other files. */
  clear(): void {
    this.entries.clear();
    this.failureCounts.clear();
    this.generation += 1;
  }
}
