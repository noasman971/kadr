// The two pictures the Transitions tab's tiles move: those of the cut a click
// would change, asked as the timeline's thumbnails are, never through the
// preview, which must not wait for tiles. Without a cut, two plain drawings.

import { thumbnailOf } from "../media/mediaCaches.svelte";
import type { FrameOfFile, FramesAtEdge } from "./cutFrames";
import { EXAMPLE_ARRIVING, EXAMPLE_LEAVING, exampleTilePicture, tilePictureOfPixels } from "./tilePictures";
import type { TilePair, TilePicture } from "./transitionDrawing";

/** What `show` keeps for no cut. */
const NO_CUT_KEY = JSON.stringify(null);

export class CutPictures {
  /** What the tiles show now: the last pictures stay while those of another cut are made. */
  pair: TilePair;

  private readonly example: TilePair;
  /** The frames shown or on their way. */
  private shownKey = "";
  /** Numbers the cuts shown: a picture that comes for an older one is dropped. */
  private showNumber = 0;

  /** Pictures of `side` pixels a side. */
  constructor(private readonly side: number) {
    this.example = {
      leaving: exampleTilePicture(EXAMPLE_LEAVING, side),
      arriving: exampleTilePicture(EXAMPLE_ARRIVING, side),
    };
    this.pair = $state.raw(this.example);
  }

  /** Whether the pictures of a cut were asked for: from then on the tiles show a cut's. */
  get hasShownACut(): boolean {
    return this.shownKey !== "" && this.shownKey !== NO_CUT_KEY;
  }

  /** Shows the two sides of a cut; `null` without a cut. The same frames again ask for nothing. */
  show(frames: FramesAtEdge | null): void {
    const key = JSON.stringify(frames);
    if (key === this.shownKey) {
      return;
    }
    this.shownKey = key;
    this.showNumber += 1;
    if (!frames) {
      this.pair = this.example;
      return;
    }
    void this.showSide("leaving", frames.leaving, this.showNumber);
    void this.showSide("arriving", frames.arriving, this.showNumber);
  }

  private async showSide(name: keyof TilePair, frame: FrameOfFile | null, showNumber: number): Promise<void> {
    const picture = (frame && (await this.pictureOf(frame))) ?? this.example[name];
    if (showNumber === this.showNumber) {
      this.pair = { ...this.pair, [name]: picture };
    }
  }

  /** The picture of `frame`; `null` when its file cannot be read. */
  private async pictureOf(frame: FrameOfFile): Promise<TilePicture | null> {
    const longestSide = Math.ceil(this.side * frame.proportion);
    try {
      const picture = await thumbnailOf({ ...frame, maxWidth: longestSide, maxHeight: longestSide });
      return tilePictureOfPixels(picture, this.side);
    } catch {
      return null;
    }
  }
}
