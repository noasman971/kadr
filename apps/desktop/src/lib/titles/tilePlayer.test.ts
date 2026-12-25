// The text sheet's tiles (decision record 0155), with a stand-in back end and
// clock: what is asked, when, and what is played from memory.

import { describe, expect, it } from "vitest";

import type { RgbaPicture } from "../api/binaryMessages";
import type { TextTileRequest } from "../api/types";
import { TICKS_PER_SECOND } from "../time/ticks";

import { PICTURES_PER_SECOND, TilePlayer, type Tile } from "./tilePlayer";

const SECOND = TICKS_PER_SECOND;
const PICTURE_BYTES = 2 * 2 * 4;

/** Lets everything under way go on until the player waits for its clock or an answer. */
const settled = (): Promise<void> => new Promise((resolve) => setTimeout(resolve));

/** A player whose clock moves with `tick`, and whose back end draws the time asked. */
function standInPlayer(options: { largestMemory?: number; moves?: boolean; fails?: (request: TextTileRequest) => boolean } = {}) {
  const asked: TextTileRequest[][] = [];
  let next: (() => void) | null = null;
  const player = new TilePlayer(
    {
      ask: async (requests) => {
        asked.push(requests);
        if (requests.some((request) => options.fails?.(request))) {
          throw new Error("no such tile");
        }
        return requests.map(pictureOf);
      },
      now: () => 0,
      wait: () => new Promise((resolve) => (next = resolve)),
      moves: () => options.moves ?? true,
    },
    options.largestMemory,
  );
  return {
    player,
    asked,
    isWaiting: () => next !== null,
    async tick(times = 1) {
      for (let count = 0; count < times; count += 1) {
        const go = next;
        next = null;
        go?.();
        await settled();
      }
    },
  };
}

/** A picture that says when it is of. */
function pictureOf(request: TextTileRequest): RgbaPicture {
  const pixels = new Uint8ClampedArray(PICTURE_BYTES);
  new DataView(pixels.buffer).setUint32(0, Math.round((request.timeTicks / SECOND) * 1000));
  return { width: 2, height: 2, pixels };
}

const timeOf = (picture: RgbaPicture): number => new DataView(picture.pixels.buffer, picture.pixels.byteOffset).getUint32(0) / 1000;

function tileOf(id: string, seconds: number | null, wholeAt = 0): Tile & { drawn: number[] } {
  const drawn: number[] = [];
  return {
    subject: { kind: "template", id },
    text: id,
    width: 2,
    height: 2,
    cycle: seconds === null ? null : { durationTicks: seconds * SECOND, wholeAtTicks: wholeAt * SECOND },
    draw: (picture) => drawn.push(timeOf(picture)),
    drawn,
  };
}

describe("the tile player", () => {
  it("asks first for every tile's whole words, in one message, and stops there for still ones", async () => {
    const { player, asked, isWaiting } = standInPlayer();
    const [one, other] = [tileOf("one", null), tileOf("other", null)];
    player.show(one);
    player.show(other);
    expect(asked).toEqual([]);
    player.play();
    await settled();
    expect(asked.map((requests) => requests.length)).toEqual([2]);
    expect([one.drawn, other.drawn]).toEqual([[0], [0]]);
    expect(isWaiting()).toBe(false);
  });

  it("draws a cycle once, from the whole words on, then plays it from memory", async () => {
    const { player, asked, tick } = standInPlayer();
    const tile = tileOf("one", 0.5, 0.25);
    const length = PICTURES_PER_SECOND / 2;
    player.show(tile);
    player.play();
    await settled();
    await tick(length - 1);
    expect(asked).toHaveLength(length);
    expect(tile.drawn).toEqual([0.25, 0.333, 0.417, 0, 0.083, 0.167]);
    await tick(length);
    expect(asked).toHaveLength(length);
    expect(tile.drawn).toHaveLength(2 * length);
  });

  it("never asks again before the last answer, nor for a tile scrolled away", async () => {
    const asked: TextTileRequest[][] = [];
    let answer: (pictures: RgbaPicture[]) => void = () => undefined;
    const player = new TilePlayer({
      ask: (requests) => {
        asked.push(requests);
        return new Promise((resolve) => (answer = resolve));
      },
      now: () => 0,
      wait: () => settled(),
      moves: () => true,
    });
    const hide = player.show(tileOf("one", 1));
    player.play();
    await settled();
    player.show(tileOf("two", 1));
    await settled();
    expect(asked).toHaveLength(1);
    hide();
    answer((asked[0] ?? []).map(pictureOf));
    await settled();
    expect(asked[1]?.map((request) => request.text)).toEqual(["two"]);
    player.pause();
  });

  it("asks nothing while paused, goes on after, and shows a kept picture at once", async () => {
    const { player, asked, tick } = standInPlayer();
    const hide = player.show(tileOf("one", 1));
    player.play();
    await settled();
    player.pause();
    await tick(3);
    const count = asked.length;
    hide();
    const back = tileOf("one", 1);
    player.show(back);
    expect(back.drawn).toEqual([0]);
    expect(asked).toHaveLength(count);
    player.play();
    await settled();
    await tick(2);
    expect(asked.length).toBeGreaterThan(count);
  });

  it("keeps only the whole words once closed", async () => {
    const { player, tick } = standInPlayer();
    player.show(tileOf("one", 1));
    player.play();
    await settled();
    await tick(5);
    expect(player.memoryInBytes).toBeGreaterThan(0);
    player.close();
    expect(player.memoryInBytes).toBe(0);
    const back = tileOf("one", 1);
    player.show(back);
    expect(back.drawn).toEqual([0]);
  });

  it("keeps its memory within bounds, the tiles away giving theirs back first", async () => {
    const { player, tick } = standInPlayer({ largestMemory: 6 * PICTURE_BYTES });
    const hide = player.show(tileOf("one", 0.5));
    player.play();
    await settled();
    await tick(5);
    hide();
    player.show(tileOf("two", 1));
    await tick(12);
    expect(player.memoryInBytes).toBe(6 * PICTURE_BYTES);
  });

  it("shows only the whole words of a tile that holds still, and moves it once it may", async () => {
    const { player, asked, isWaiting, tick } = standInPlayer();
    const still = { ...tileOf("one", 1, 0.5), isStill: true };
    const hide = player.show(still);
    player.play();
    await settled();
    expect(still.drawn).toEqual([0.5]);
    expect(isWaiting()).toBe(false);
    // The pointer came on it: the tab shows it again, moving.
    hide();
    const moving = tileOf("one", 1, 0.5);
    player.show(moving);
    await settled();
    await tick(2);
    expect(asked.length).toBeGreaterThan(1);
    expect(moving.drawn.length).toBeGreaterThan(1);
    player.pause();
  });

  it("asks for nothing when the tab opens again, whatever title was selected meanwhile", async () => {
    const { player, asked, tick } = standInPlayer();
    const open = async (words: string): Promise<() => void> => {
      player.sayWords(words);
      const hide = player.show(tileOf(words || "own name", 0.5));
      player.play();
      await settled();
      await tick(PICTURES_PER_SECOND);
      return () => {
        hide();
        player.pause();
      };
    };
    (await open(""))();
    (await open("a title's words"))();
    const count = asked.length;
    (await open(""))();
    expect(asked.length).toBe(count);
  });

  it("forgets the tiles that said a title's words once they say others", async () => {
    const { player } = standInPlayer();
    player.sayWords("older words");
    player.show(tileOf("older words", null))();
    player.show(tileOf("Neon", null));
    const hide = player.show(tileOf("older words", null));
    player.play();
    await settled();
    hide();
    player.pause();
    player.sayWords("newer words");
    const [older, name] = [tileOf("older words", null), tileOf("Neon", null)];
    player.show(older);
    player.show(name);
    expect(older.drawn).toEqual([]);
    expect(name.drawn).toEqual([0]);
  });

  it("leaves out a tile that cannot be drawn, and still draws the others", async () => {
    const { player, asked, tick } = standInPlayer({ fails: (request) => request.text === "bad" });
    const good = tileOf("good", 1);
    player.show(tileOf("bad", 1));
    player.show(good);
    player.play();
    await settled();
    await tick(2);
    expect(good.drawn).toHaveLength(3);
    expect(asked.slice(3).flat().every((request) => request.text === "good")).toBe(true);
  });

  it("draws a forgotten tile anew, even when its picture was on its way", async () => {
    const answers: Array<(pictures: RgbaPicture[]) => void> = [];
    const player = new TilePlayer({
      ask: () => new Promise((resolve) => answers.push(resolve)),
      now: () => 0,
      wait: () => settled(),
      moves: () => true,
    });
    const hide = player.show(tileOf("one", null));
    player.play();
    hide();
    player.forget({ kind: "template", id: "one" });
    answers[0]?.([pictureOf({ subject: { kind: "template", id: "one" }, text: "one", width: 2, height: 2, timeTicks: 0 })]);
    await settled();
    const again = tileOf("one", null);
    player.show(again);
    await settled();
    expect(again.drawn).toEqual([]);
    expect(answers).toHaveLength(2);
  });

  it("shows only whole words to someone who asked for less motion", async () => {
    const { player, asked, isWaiting } = standInPlayer({ moves: false });
    player.show(tileOf("one", 1, 0.5));
    player.play();
    await settled();
    expect(asked.flat().map((request) => request.timeTicks)).toEqual([SECOND / 2]);
    expect(isWaiting()).toBe(false);
  });
});
