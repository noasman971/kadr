// The waveforms the touch timeline draws on its sound lanes, asked once per
// file while a project is open (the back end keeps them between projects).
// Asking for one not made yet starts making it and answers `null`: the
// timeline draws the sound's block alone, and draws again when it arrives.

import type { Waveform } from "$desktop/api/binaryMessages";

/** What the cache needs from the page (tests give fakes). */
export interface WaveformSource {
  fetchWaveform(mediaId: number): Promise<Waveform>;
  /** Hears that a waveform arrived: the timeline draws again. */
  onArrived(): void;
}

export class WaveformCache {
  /** By file; `null` while it is made, or when the file cannot be read. */
  private readonly entries = new Map<string, Waveform | null>();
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
        // Not asked again until another project is opened.
      },
    );
    return null;
  }

  /** Forgets everything, answers still to come included: another project is open, whose media numbers name other files. */
  clear(): void {
    this.entries.clear();
    this.generation += 1;
  }
}
