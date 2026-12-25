// Listening to a found sound before choosing it (docs/ux.md, "Music and sounds"): one at
// a time, in memory only. The phone's app imports this file too: no package, no
// component, no store.

/** What the list shows of the sound being listened to. */
export interface Listening {
  soundId: string;
  /** Asked for, or playing. */
  state: "loading" | "playing";
  /** How much of the sound was heard, 0 to 1. */
  progress: number;
}

/** Plays the MP3 bytes the back end gives, through the page's own player. */
export class SoundListener {
  private audio: HTMLAudioElement | null = null;
  private address: string | null = null;
  /** Numbers the listenings: what an earlier one still answers is dropped. */
  private listeningNumber = 0;
  private listening: Listening | null = null;

  /**
   * `fetchSound` gives the bytes; `stopFetching` ends that early; `show`
   * receives what plays each time it changes; `fail` is told why a sound could
   * not be heard.
   */
  constructor(
    private readonly fetchSound: (soundId: string) => Promise<ArrayBuffer>,
    private readonly stopFetching: () => void,
    private readonly show: (listening: Listening | null) => void,
    private readonly fail: (error: unknown) => void,
  ) {}

  /**
   * Plays `soundId`, stopping the one before. `lengthInSeconds` is the whole
   * sound's when known: a piece of music is heard from its first part only.
   */
  async listen(soundId: string, lengthInSeconds: number | null, volume: number): Promise<void> {
    this.stop();
    const listeningNumber = this.listeningNumber;
    const isCurrent = () => listeningNumber === this.listeningNumber;
    this.change({ soundId, state: "loading", progress: 0 });
    try {
      const bytes = await this.fetchSound(soundId);
      if (!isCurrent()) {
        return;
      }
      const audio = new Audio();
      this.audio = audio;
      this.address = URL.createObjectURL(new Blob([bytes], { type: "audio/mpeg" }));
      audio.src = this.address;
      audio.volume = volume;
      audio.addEventListener("timeupdate", () => {
        const length = lengthInSeconds ?? audio.duration;
        if (isCurrent() && Number.isFinite(length) && length > 0) {
          this.change({ soundId, state: "playing", progress: Math.min(1, audio.currentTime / length) });
        }
      });
      // The end of what was fetched, or of the sound. A piece cut in the
      // middle may end with an error instead: it was heard all the same.
      audio.addEventListener("ended", () => isCurrent() && this.stop());
      audio.addEventListener("error", () => {
        if (isCurrent()) {
          const wasHeard = audio.currentTime > 0;
          this.stop();
          if (!wasHeard) {
            this.fail(audio.error);
          }
        }
      });
      await audio.play();
      if (isCurrent()) {
        this.change({ soundId, state: "playing", progress: 0 });
      }
    } catch (error) {
      if (isCurrent()) {
        this.stop();
        this.fail(error);
      }
    }
  }

  /** Stops what is playing or being fetched; nothing else changes. */
  stop(): void {
    this.listeningNumber += 1;
    if (this.listening === null) {
      return;
    }
    if (this.listening.state === "loading") {
      this.stopFetching();
    }
    this.audio?.pause();
    this.audio?.removeAttribute("src");
    this.audio = null;
    if (this.address !== null) {
      URL.revokeObjectURL(this.address);
      this.address = null;
    }
    this.change(null);
  }

  private change(listening: Listening | null): void {
    this.listening = listening;
    this.show(listening);
  }
}
