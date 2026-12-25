// Plays the tiles of the phone's text sheet and of the computer's Text tab: a
// few words in each template, lettering or animation, moving on canvases
// (decision record 0155). The back end draws the pictures; a phone's battery and
// both apps' previews must not pay for them, so:
//
// - only the tiles on the screen are asked for, all in one message, and never
//   before the last answer came;
// - each tile's cycle is drawn once, then played again from memory, which is
//   bounded: the tiles scrolled away longest give theirs back;
// - the picture where all of a tile's words show is kept, so that scrolling
//   back shows it at once;
// - nothing runs while the player is paused (the list closed, the preview
//   playing), nor once nothing on the screen moves.

import type { RgbaPicture } from "../api/binaryMessages";
import type { TextTileRequest, TextTileSubject, TileCycleView } from "../api/types";
import { TICKS_PER_SECOND } from "../time/ticks";

/** How many pictures of a moving tile are shown in a second, at most. */
export const PICTURES_PER_SECOND = 12;
/** The most tiles the back end draws in one message (`text_library.rs`). */
const MOST_TILES_ASKED = 64;
/** What the moving pictures kept may take. */
const LARGEST_MEMORY_IN_BYTES = 64 * 1024 * 1024;

/** A tile on the screen. */
export interface Tile {
  subject: TextTileSubject;
  text: string;
  /** Its size, in real pixels. */
  width: number;
  height: number;
  /** How it plays; `null` for one that never moves. */
  cycle: TileCycleView | null;
  /** Shows only the picture with all its words, whatever its cycle. */
  isStill?: boolean;
  draw(picture: RgbaPicture): void;
}

export interface TilePlayerDependencies {
  /** Draws the tiles asked, in the order asked. */
  ask(requests: TextTileRequest[]): Promise<RgbaPicture[]>;
  /** The time, in milliseconds. */
  now(): number;
  wait(milliseconds: number): Promise<void>;
  /** Whether tiles move at all (not for someone who asked for less motion). */
  moves(): boolean;
}

/** What is kept of a tile. */
interface Film {
  /** The words it says. */
  text: string;
  /** The picture with all the words. */
  still: RgbaPicture | null;
  /** The pictures of its cycle drawn so far, by their place in it. */
  pictures: Map<number, RgbaPicture>;
  /** What they take, those alike counted once. */
  bytes: number;
  /** The step its cycle started at. */
  startStep: number;
  /** The last step it was on the screen. */
  lastStep: number;
  /** The picture on its canvas now. */
  drawn: RgbaPicture | null;
  /** The back end could not draw it: it is not asked again. */
  hasFailed: boolean;
}

export class TilePlayer {
  private readonly shown = new Map<string, Tile>();
  private readonly films = new Map<string, Film>();
  /** The words of a title the tiles say; empty when each says its own name. */
  private words = "";
  private isPlaying = false;
  private isRunning = false;
  /** How many pictures were shown since the player was made. */
  private step = 0;

  constructor(
    private readonly dependencies: TilePlayerDependencies,
    private readonly largestMemoryInBytes = LARGEST_MEMORY_IN_BYTES,
  ) {}

  /** A tile came on the screen: its kept picture is drawn at once. Answers how to take it away. */
  show(tile: Tile): () => void {
    const key = keyOf(tile);
    const film = this.filmOf(tile);
    film.startStep = this.step;
    film.drawn = null;
    this.shown.set(key, tile);
    if (film.still) {
      this.draw(tile, film, film.still);
    }
    void this.run();
    return () => {
      if (this.shown.get(key) === tile) {
        this.shown.delete(key);
      }
    };
  }

  play(): void {
    this.isPlaying = true;
    void this.run();
  }

  /** Stops where it is; nothing more is asked. */
  pause(): void {
    this.isPlaying = false;
  }

  /** The sheet closed: only the still pictures are kept for the next time. */
  close(): void {
    this.pause();
    this.shown.clear();
    this.films.forEach(giveBackPictures);
  }

  /** Forgets the tiles of `subject`: what it names has changed. */
  forget(subject: TextTileSubject): void {
    for (const key of [...this.films.keys()]) {
      if (key.startsWith(JSON.stringify(subject))) {
        this.films.delete(key);
      }
    }
  }

  /**
   * The words of a title that every tile says from now on; empty when each says
   * its own name. Those that said the words before are forgotten: they are
   * nobody's any more, while the names come back.
   */
  sayWords(words: string): void {
    const older = this.words;
    this.words = words;
    if (older === "" || older === words) {
      return;
    }
    for (const [key, film] of [...this.films]) {
      if (film.text === older) {
        this.films.delete(key);
      }
    }
  }

  /** How much memory the moving pictures take. */
  get memoryInBytes(): number {
    return [...this.films.values()].reduce((bytes, film) => bytes + film.bytes, 0);
  }

  private async run(): Promise<void> {
    if (this.isRunning) {
      return;
    }
    this.isRunning = true;
    try {
      while (this.isPlaying && this.shown.size > 0) {
        const startedAt = this.dependencies.now();
        const isWaitingForStills = await this.showNextPictures();
        if (!this.isPlaying || (!isWaitingForStills && ![...this.shown.values()].some((tile) => this.isStillToPlay(tile)))) {
          break;
        }
        if (!isWaitingForStills) {
          this.step += 1;
          await this.dependencies.wait(Math.max(0, 1000 / PICTURES_PER_SECOND - (this.dependencies.now() - startedAt)));
        }
      }
    } finally {
      this.isRunning = false;
    }
  }

  /**
   * Draws every tile's picture for this step, asking for those not kept; the
   * still pictures come first, alone, so that a list shows quickly. Answers
   * whether that is what it did.
   */
  private async showNextPictures(): Promise<boolean> {
    const tiles = [...this.shown.values()].filter((tile) => !this.filmOf(tile).hasFailed);
    const withoutStill = tiles.filter((tile) => !this.filmOf(tile).still);
    if (withoutStill.length > 0) {
      await this.film(withoutStill, (tile) => wholePlaceOf(tile));
      return true;
    }
    const missing = tiles.filter((tile) => !this.filmOf(tile).pictures.has(this.placeNow(tile)) && this.isMoving(tile));
    const fresh = await this.film(missing, (tile) => this.placeNow(tile));
    if (!this.isPlaying) {
      return false;
    }
    for (const tile of tiles) {
      const film = this.filmOf(tile);
      const picture = fresh.get(tile) ?? film.pictures.get(this.placeNow(tile)) ?? film.still;
      film.lastStep = this.step;
      // It may have been scrolled away while the pictures were drawn.
      if (picture && this.shown.get(keyOf(tile)) === tile) {
        this.draw(tile, film, picture);
      }
    }
    return false;
  }

  /** Asks for the picture of each of `tiles` at its `placeOf`, and keeps them. */
  private async film(tiles: Tile[], placeOf: (tile: Tile) => number): Promise<Map<Tile, RgbaPicture>> {
    // Each film is taken now: one forgotten meanwhile is not filled again.
    const asked = tiles
      .slice(0, MOST_TILES_ASKED)
      .map((tile) => ({ tile, place: placeOf(tile), film: this.filmOf(tile) }));
    const fresh = new Map<Tile, RgbaPicture>();
    if (asked.length === 0) {
      return fresh;
    }
    const pictures = await this.ask(asked.map(({ tile, place }) => requestOf(tile, place)));
    asked.forEach(({ tile, place, film }, index) => {
      const picture = pictures[index];
      if (!picture) {
        film.hasFailed = true;
        return;
      }
      const kept = this.keep(film, place, picture);
      fresh.set(tile, kept);
      if (!film.still) {
        film.still = kept;
        this.draw(tile, film, kept);
      }
    });
    return fresh;
  }

  /** The pictures asked; when the message fails, each alone, `null` for the ones that cannot be drawn. */
  private async ask(requests: TextTileRequest[]): Promise<Array<RgbaPicture | null>> {
    try {
      return await this.dependencies.ask(requests);
    } catch {
      if (requests.length === 1) {
        return [null];
      }
    }
    const pictures: Array<RgbaPicture | null> = [];
    for (const request of requests) {
      pictures.push(...(await this.ask([request])));
    }
    return pictures;
  }

  /** Keeps `picture` at `place` of `film`; one that did not change since the last is kept once. */
  private keep(film: Film, place: number, picture: RgbaPicture): RgbaPicture {
    const alike = [film.pictures.get(place - 1), film.still].find((other) => other && areSame(other, picture));
    // The pictures of a message share its bytes: a kept one takes its own.
    const kept = alike ?? { ...picture, pixels: picture.pixels.slice() };
    if (alike || this.makeRoomFor(kept)) {
      film.pictures.set(place, kept);
      film.bytes += alike ? 0 : kept.pixels.byteLength;
    }
    return kept;
  }

  /** Whether `picture` can be kept, the tiles scrolled away longest giving back theirs. */
  private makeRoomFor(picture: RgbaPicture): boolean {
    const isOnScreen = new Set([...this.shown.keys()].map((key) => this.films.get(key)));
    const away = [...this.films.values()]
      .filter((film) => !isOnScreen.has(film) && film.pictures.size > 0)
      .sort((one, other) => one.lastStep - other.lastStep);
    while (this.memoryInBytes + picture.pixels.byteLength > this.largestMemoryInBytes) {
      const oldest = away.shift();
      if (!oldest) {
        return false;
      }
      giveBackPictures(oldest);
    }
    return true;
  }

  private draw(tile: Tile, film: Film, picture: RgbaPicture): void {
    if (film.drawn !== picture) {
      film.drawn = picture;
      tile.draw(picture);
    }
  }

  private filmOf(tile: Tile): Film {
    const key = keyOf(tile);
    let film = this.films.get(key);
    if (!film) {
      film = { text: tile.text, still: null, pictures: new Map(), bytes: 0, startStep: this.step, lastStep: this.step, drawn: null, hasFailed: false };
      this.films.set(key, film);
    }
    return film;
  }

  private isMoving(tile: Tile): boolean {
    return tile.cycle !== null && !tile.isStill && this.dependencies.moves();
  }

  private isStillToPlay(tile: Tile): boolean {
    const film = this.filmOf(tile);
    return !film.hasFailed && (this.isMoving(tile) || !film.still);
  }

  /** The place in its cycle a tile shows now: it starts from the picture with all the words. */
  private placeNow(tile: Tile): number {
    return this.isMoving(tile)
      ? (wholePlaceOf(tile) + this.step - this.filmOf(tile).startStep) % pictureCountOf(tile)
      : wholePlaceOf(tile);
  }
}

function keyOf(tile: Tile): string {
  return `${JSON.stringify(tile.subject)} ${tile.width}x${tile.height} ${tile.text}`;
}

/** How many pictures a tile's cycle has. */
function pictureCountOf(tile: Tile): number {
  return tile.cycle ? Math.max(1, Math.round((tile.cycle.durationTicks / TICKS_PER_SECOND) * PICTURES_PER_SECOND)) : 1;
}

/** The first picture of the cycle with all the words. */
function wholePlaceOf(tile: Tile): number {
  if (!tile.cycle || tile.cycle.durationTicks <= 0) {
    return 0;
  }
  const count = pictureCountOf(tile);
  return Math.ceil((tile.cycle.wholeAtTicks * count) / tile.cycle.durationTicks) % count;
}

function requestOf(tile: Tile, place: number): TextTileRequest {
  const { subject, text, width, height, cycle } = tile;
  const timeTicks = cycle ? Math.round((place * cycle.durationTicks) / pictureCountOf(tile)) : 0;
  return { subject, text, width, height, timeTicks };
}

function giveBackPictures(film: Film): void {
  film.pictures.clear();
  film.bytes = 0;
}

function areSame(one: RgbaPicture, other: RgbaPicture): boolean {
  const [first, second] = [one, other].map(({ pixels }) => new Uint32Array(pixels.buffer, pixels.byteOffset, pixels.length / 4));
  return !!first && !!second && first.length === second.length && first.every((pixel, index) => pixel === second[index]);
}
