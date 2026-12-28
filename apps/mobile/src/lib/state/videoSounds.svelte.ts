// The sound of YouTube videos on the phone (decision record 0162): what the link
// in the field of *Music and sounds* leads to, and the additions running. The
// desktop's work (`$desktop/sounds/videoSounds.ts`), with the phone's back end;
// where a sound goes and what it does to the screen are the sheet's
// (`soundFinder.svelte.ts`).

import type { AddVideoSoundRequest, VideoLinkView, VideoSoundProgress } from "$desktop/api/types";
import { videoStepFraction } from "$desktop/sounds/videoLink";
import {
  TypedLinkReader,
  VideoSoundAdder,
  type TypedLink,
  type VideoSoundAddition,
  type VideoSoundAdditions,
  type VideoSoundOutcome,
} from "$desktop/sounds/videoSounds";

import * as backend from "../api/editorBackend";

/** Where the download ends and the conversion starts, on one line that shows both. */
const DOWNLOAD_SHARE = 0.5;

export class VideoSounds {
  /** The link in the field; `null` when it holds words. */
  typed = $state.raw<TypedLink | null>(null);
  additions = $state.raw<VideoSoundAdditions>({});

  private readonly reader: TypedLinkReader;
  private readonly adder = new VideoSoundAdder(
    (request, onProgress) => backend.addVideoSound(request, onProgress),
    (soundId) => backend.stopSoundWork({ type: "adding", soundId }),
    (additions) => (this.additions = additions),
  );

  constructor(explain: (error: unknown) => void) {
    this.reader = new TypedLinkReader(
      (text) => backend.readVideoLink(text),
      (typed) => (this.typed = typed),
      explain,
    );
  }

  /** The additions under way, those that failed left out. */
  get running(): VideoSoundAddition[] {
    return Object.values(this.additions).filter((addition) => addition.failure === null);
  }

  /** How far each of them is, 0 to 1; `null` when it cannot be told. */
  get fractions(): Array<number | null> {
    return this.running.map((addition) => fractionOfAll(addition.progress));
  }

  /** The additions that the card of the link in the field does not show. */
  get withoutCard(): VideoSoundAddition[] {
    return Object.values(this.additions).filter((addition) => addition.soundId !== this.typed?.video?.soundId);
  }

  /** What is known of the video named `soundId`, when its link is in the field. */
  typedVideo(soundId: string): VideoLinkView | null {
    const video = this.typed?.video ?? null;
    return video?.soundId === soundId ? video : null;
  }

  /** Reads what is in the field. Returns whether it is a link, which is no search. */
  read(text: string): boolean {
    return this.reader.read(text);
  }

  async add(soundId: string, request: AddVideoSoundRequest): Promise<VideoSoundOutcome> {
    const outcome = await this.adder.add(soundId, request);
    // On the computer, the programs may be there now.
    void this.reader.lookAgain();
    return outcome;
  }

  /** Stops an addition, or forgets that it failed. */
  giveUp(soundId: string): void {
    this.adder.giveUp(soundId);
  }

  /** The project was left. */
  forget(): void {
    this.reader.read("");
    this.adder.forget();
  }
}

/** How far a sound is from its download to the end of its conversion. */
function fractionOfAll(progress: VideoSoundProgress): number | null {
  const fraction = videoStepFraction(progress);
  if (fraction === null) {
    return null;
  }
  return progress.type === "converting" ? DOWNLOAD_SHARE + fraction * (1 - DOWNLOAD_SHARE) : fraction * DOWNLOAD_SHARE;
}
