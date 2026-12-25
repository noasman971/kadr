// Asks for the pictures of the look tiles (decision record 0158): at once for a
// clip just shown, then again once the playhead has rested or the clip changed.
// One question at a time, and an answer to an older one is dropped: a phone has
// few video decoders. The last pictures stay until the new ones are there.

import type { RgbaPicture } from "../api/binaryMessages";
import type { ClipView } from "../api/types";

/** How long the playhead rests before the tiles follow it, in milliseconds. */
const REST_BEFORE_ASKING = 300;

/** What the tiles show. */
export interface LookTilesWanted {
  clipId: number;
  openingIdentity: number | null;
  timeTicks: number;
  /** What the clip's picture depends on (`clipPictureKey`). */
  pictureKey: string;
}

/** Changes when anything of the clip but its look does: the tiles show all the looks already. */
export function clipPictureKey(clip: ClipView): string {
  return JSON.stringify({ ...clip, colorLut: null });
}

function isSameClip(one: LookTilesWanted | null, other: LookTilesWanted): boolean {
  return one !== null && one.clipId === other.clipId && one.openingIdentity === other.openingIdentity;
}

function isSamePicture(one: LookTilesWanted | null, other: LookTilesWanted): boolean {
  return isSameClip(one, other) && one?.timeTicks === other.timeTicks && one.pictureKey === other.pictureKey;
}

export class LookTileLoader {
  private wanted: LookTilesWanted | null = null;
  /** What the pictures given to `show` are of. */
  private shown: LookTilesWanted | null = null;
  private rest: ReturnType<typeof setTimeout> | undefined;
  private isAsking = false;
  /** Asked for while another answer was awaited. */
  private isDue = false;

  /** `show` receives the pictures, in the order of `LOOK_TILES`; `null` for a clip without any yet. */
  constructor(
    private readonly ask: (wanted: LookTilesWanted) => Promise<RgbaPicture[]>,
    private readonly show: (pictures: RgbaPicture[] | null) => void,
  ) {}

  want(wanted: LookTilesWanted): void {
    const before = this.wanted;
    if (isSamePicture(before, wanted)) {
      return;
    }
    this.wanted = wanted;
    clearTimeout(this.rest);
    if (isSameClip(before, wanted)) {
      this.rest = setTimeout(() => void this.load(), REST_BEFORE_ASKING);
      return;
    }
    if (!isSameClip(this.shown, wanted)) {
      this.forgetPictures();
    }
    if (!isSamePicture(this.shown, wanted)) {
      void this.load();
    }
  }

  /** The tiles are no longer on the screen; their pictures stay for when they come back. */
  stop(): void {
    this.wanted = null;
    this.isDue = false;
    clearTimeout(this.rest);
  }

  /** The clip is gone: its pictures go too. */
  forget(): void {
    this.stop();
    this.forgetPictures();
  }

  private forgetPictures(): void {
    this.shown = null;
    this.show(null);
  }

  private async load(): Promise<void> {
    const wanted = this.wanted;
    if (!wanted || this.isAsking) {
      this.isDue = wanted !== null;
      return;
    }
    this.isAsking = true;
    try {
      const pictures = await this.ask(wanted);
      if (this.wanted === wanted) {
        this.shown = wanted;
        this.show(pictures);
      }
    } catch {
      // The tiles keep what they show, or their names alone: a look can still be chosen.
    } finally {
      this.isAsking = false;
    }
    if (this.isDue) {
      this.isDue = false;
      await this.load();
    }
  }
}
