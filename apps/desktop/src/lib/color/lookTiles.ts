// Asks for the pictures of the look tiles (decision record 0158): at once for a
// clip just shown, then again once the playhead has rested or the clip changed.
// One question at a time, as a phone has few video decoders. The last pictures
// stay until the new ones are there; an answer about another clip, or about this
// one as it was before a change, is dropped.

import type { RgbaPicture } from "../api/binaryMessages";
import type { ClipView, ProjectView } from "../api/types";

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

/** What the tiles of `clip` show when the playhead is at `playheadTicks`. */
export function lookTilesWanted(view: ProjectView, clip: ClipView, playheadTicks: number): LookTilesWanted {
  return {
    clipId: clip.id,
    openingIdentity: view.openingIdentity,
    timeTicks: momentShown(clip, playheadTicks),
    pictureKey: clipPictureKey(view, clip),
  };
}

/** The playhead brought onto the clip. A picture and a held frame are the same at any moment. */
function momentShown(clip: ClipView, playheadTicks: number): number {
  if (clip.kind === "image" || clip.kind === "freezeFrame") {
    return clip.startTicks;
  }
  return Math.max(clip.startTicks, Math.min(playheadTicks, clip.startTicks + clip.durationTicks - 1));
}

/**
 * Changes when anything of the clip but its look does: the tiles show all the
 * looks already. The view does not say where a blur is on each frame: with one,
 * every change of the project counts, or a tile could go on showing what a blur
 * moved since hides.
 */
function clipPictureKey(view: ProjectView, clip: ClipView): string {
  const revision = clip.trackedBlurs.length > 0 ? view.revision : null;
  return JSON.stringify({ ...clip, colorLut: null, revision });
}

function isSameClip(one: LookTilesWanted | null, other: LookTilesWanted): boolean {
  return one !== null && one.clipId === other.clipId && one.openingIdentity === other.openingIdentity;
}

/** Whether both are of the same clip in the same state, at any moment. */
function isUnchangedClip(one: LookTilesWanted | null, other: LookTilesWanted): boolean {
  return isSameClip(one, other) && one?.pictureKey === other.pictureKey;
}

function isSamePicture(one: LookTilesWanted | null, other: LookTilesWanted): boolean {
  return isUnchangedClip(one, other) && one?.timeTicks === other.timeTicks;
}

export class LookTileLoader {
  private wanted: LookTilesWanted | null = null;
  /** What the pictures given to `show` are of. */
  private shown: LookTilesWanted | null = null;
  private rest: ReturnType<typeof setTimeout> | undefined;
  private isAsking = false;
  /** Asked for while another answer was awaited. */
  private isDue = false;

  /**
   * `show` receives the pictures, in the order of `LOOK_TILES`; `null` for a clip
   * without any yet. `tellComing` says whether the first ones of a clip are on
   * their way: a frame of a large video can take seconds.
   */
  constructor(
    private readonly ask: (wanted: LookTilesWanted) => Promise<RgbaPicture[]>,
    private readonly show: (pictures: RgbaPicture[] | null) => void,
    private readonly tellComing: (areComing: boolean) => void = () => {},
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
    if (wanted) {
      this.tellComing(this.shown === null);
    }
    if (!wanted || this.isAsking) {
      this.isDue = wanted !== null;
      return;
    }
    this.isAsking = true;
    try {
      const pictures = await this.ask(wanted);
      // The playhead may have gone on since (during playback, it always has).
      if (this.wanted && isUnchangedClip(wanted, this.wanted)) {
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
    } else {
      this.tellComing(false);
    }
  }
}
