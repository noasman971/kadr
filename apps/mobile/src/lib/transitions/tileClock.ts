// The one clock every moving tile of a sheet follows: a single
// `requestAnimationFrame` loop that runs only while a tile is on the screen,
// and draws at most 24 times a second. All tiles show the same moment.

/** The least time between two drawings, a little under 1/24 s: the screen's own frames decide the rest. */
export const TILE_FRAME_MILLISECONDS = 1000 / 24 - 2;
/** How long a tile's transition lasts, and how long each picture rests before the next one. */
const MOVING_MILLISECONDS = 1000;
const RESTING_MILLISECONDS = 650;

/** What the clock needs from the page (tests give fakes). */
export interface TileClockHost {
  requestFrame(callback: (now: number) => void): number;
  cancelFrame(handle: number): void;
}

/** Where a tile's loop is. */
export interface LoopMoment {
  /** How far its transition is, from 0 to 1. */
  progress: number;
  /**
   * Whether the second picture gives way to the first: every other time, so
   * that the loop never jumps back.
   */
  isReturning: boolean;
}

/** Where the loop is `milliseconds` after it started. */
export function loopMomentAt(milliseconds: number): LoopMoment {
  const lap = MOVING_MILLISECONDS + RESTING_MILLISECONDS;
  const inLap = milliseconds % lap;
  return {
    progress: Math.min(Math.max((inLap - RESTING_MILLISECONDS / 2) / MOVING_MILLISECONDS, 0), 1),
    isReturning: Math.floor(milliseconds / lap) % 2 === 1,
  };
}

/** Draws a tile at `moment`. */
export type DrawTile = (moment: LoopMoment) => void;

export class TileClock {
  private readonly tiles = new Set<DrawTile>();
  private frame: number | null = null;
  private startedAt: number | null = null;
  private drawnAt = Number.NEGATIVE_INFINITY;

  constructor(
    private readonly host: TileClockHost = {
      requestFrame: (callback) => requestAnimationFrame(callback),
      cancelFrame: (handle) => cancelAnimationFrame(handle),
    },
  ) {}

  /** Draws a tile at each step from now on, until the function it answers is called. */
  add(draw: DrawTile): () => void {
    this.tiles.add(draw);
    this.frame ??= this.host.requestFrame(this.step);
    return () => {
      this.tiles.delete(draw);
      if (this.tiles.size === 0 && this.frame !== null) {
        this.host.cancelFrame(this.frame);
        this.frame = null;
      }
    };
  }

  private readonly step = (now: number): void => {
    this.frame = this.host.requestFrame(this.step);
    if (now - this.drawnAt < TILE_FRAME_MILLISECONDS) {
      return;
    }
    this.drawnAt = now;
    this.startedAt ??= now;
    const moment = loopMomentAt(now - this.startedAt);
    for (const draw of this.tiles) {
      draw(moment);
    }
  };
}
