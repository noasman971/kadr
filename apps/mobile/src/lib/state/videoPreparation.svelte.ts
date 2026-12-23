// How far the open project's videos are prepared (decision records 0046, 0146, 0073
// and 0074): the phone makes a small copy of each. Where its GPU reads the videos,
// nobody waits for them and nothing is said. Elsewhere the preview is slower until
// then: the editor says so quietly, and leaves the screen on meanwhile, since Android
// stops an app nobody sees.

import { videoPreparation, type VideoPreparation } from "../api/mobileBackend";

/** How often the back end is asked, in milliseconds. */
export const PREPARATION_ASKED_EVERY = 1000;

export class PreparedVideos {
  /** What is left to prepare; `null` when nothing is, or nothing is known. */
  current = $state<VideoPreparation | null>(null);

  /**
   * The part done, in whole percent, when the preview is slower until all is: never 100
   * while something is left.
   */
  readonly percent = $derived(
    this.current?.isPreviewSlower ? Math.min(99, Math.floor(this.current.fraction * 100)) : null,
  );

  /** Asks the back end until everything is prepared, or until the answer is called. */
  follow(): () => void {
    let isFollowed = true;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const ask = async () => {
      const answer = await videoPreparation().catch(() => null);
      if (!isFollowed) {
        return;
      }
      const isLeft = answer !== null && answer.preparedCount < answer.videoCount;
      this.current = isLeft ? answer : null;
      if (isLeft) {
        timer = setTimeout(() => void ask(), PREPARATION_ASKED_EVERY);
      }
    };
    void ask();
    return () => {
      isFollowed = false;
      clearTimeout(timer);
    };
  }

  /** The project is left. */
  forget(): void {
    this.current = null;
  }
}
