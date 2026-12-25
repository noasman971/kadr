import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type { RgbaPicture } from "../api/binaryMessages";
import type { ColorLutView } from "../api/types";
import { englishMessages as en } from "../i18n/messages.en";
import { frenchMessages as fr } from "../i18n/messages.fr";
import { LookTileLoader, type LookTilesWanted } from "./lookTiles";
import { LOOK_TILES, chosenTileOf, isLookMissing, lookNameKey, lookTileProportion, readyLookOf } from "./readyLooks";

function lut(filePath: string, isMissing = false): ColorLutView {
  return { effectId: 1, filePath, fileName: "", strength: 0.7, isMissing, isEnabled: true };
}

describe("ready looks", () => {
  it("have a name of their own in both languages", () => {
    for (const messages of [en, fr]) {
      const names = LOOK_TILES.map((tile) => messages[lookNameKey(tile)]);
      expect(names.every((name) => name.length > 0)).toBe(true);
      expect(new Set(names).size).toBe(13);
    }
  });

  it("are known by the end of their path, on any computer", () => {
    expect(readyLookOf(lut("C:\\Users\\sam\\kadr\\looks\\kadr-look-night.cube"))).toBe("night");
    expect(readyLookOf(lut("/storage/emulated/0/Looks/kadr-look-black-and-white.cube"))).toBe("black-and-white");
    expect(readyLookOf(lut("C:/looks/my-kadr-look-night.cube"))).toBeNull();
    expect(readyLookOf(lut("C:/looks/kadr-look-noon.cube"))).toBeNull();
    expect(chosenTileOf(null)).toBe("none");
    expect(chosenTileOf(lut("C:/looks/film.cube"))).toBeNull();
  });

  it("are never missing, unlike the user's files", () => {
    expect(isLookMissing(lut("C:/gone/kadr-look-deep.cube", true))).toBe(false);
    expect(isLookMissing(lut("C:/gone/film.cube", true))).toBe(true);
    expect(isLookMissing(lut("C:/looks/film.cube"))).toBe(false);
  });

  it("are shown on tiles with the picture's proportions, within reason", () => {
    expect(lookTileProportion({ width: 160, height: 120 })).toBeCloseTo(4 / 3);
    expect(lookTileProportion({ width: 240, height: 135 })).toBeCloseTo(4 / 3);
    expect(lookTileProportion({ width: 135, height: 240 })).toBeCloseTo(3 / 4);
    expect(lookTileProportion({ width: 100, height: 100 })).toBe(1);
  });
});

describe("LookTileLoader", () => {
  beforeEach(() => vi.useFakeTimers());
  afterEach(() => vi.useRealTimers());

  const at = (timeTicks: number, clipId = 1): LookTilesWanted => ({ clipId, openingIdentity: 7, timeTicks, pictureKey: "" });
  const picture = (width: number): RgbaPicture[] => [{ width, height: 1, pixels: new Uint8ClampedArray(4 * width) }];

  function loader() {
    const answers: Array<(pictures: RgbaPicture[]) => void> = [];
    const ask = vi.fn((_: LookTilesWanted) => new Promise<RgbaPicture[]>((resolve) => answers.push(resolve)));
    const show = vi.fn();
    const answer = async (index: number, pictures: RgbaPicture[]) => {
      answers[index]?.(pictures);
      await vi.advanceTimersByTimeAsync(0);
    };
    return { tiles: new LookTileLoader(ask, show), ask, show, answer };
  }

  it("asks at once for a clip, then when the playhead rests, keeping the pictures meanwhile", async () => {
    const { tiles, ask, show, answer } = loader();
    tiles.want(at(0));
    expect(ask).toHaveBeenCalledTimes(1);
    expect(show).toHaveBeenLastCalledWith(null);
    await answer(0, picture(1));
    expect(show).toHaveBeenLastCalledWith(picture(1));

    for (let timeTicks = 1; timeTicks <= 5; timeTicks += 1) {
      tiles.want(at(timeTicks));
      await vi.advanceTimersByTimeAsync(100);
    }
    expect(ask).toHaveBeenCalledTimes(1);
    await vi.advanceTimersByTimeAsync(300);
    expect(ask).toHaveBeenCalledTimes(2);
    expect(ask).toHaveBeenLastCalledWith(at(5));
    expect(show).toHaveBeenCalledTimes(2);
  });

  it("drops the answer to an older question, and asks one at a time", async () => {
    const { tiles, ask, show, answer } = loader();
    tiles.want(at(0));
    tiles.want(at(0, 2));
    expect(ask).toHaveBeenCalledTimes(1);
    await answer(0, picture(1));
    expect(show).not.toHaveBeenCalledWith(picture(1));
    expect(ask).toHaveBeenLastCalledWith(at(0, 2));
    await answer(1, picture(2));
    expect(show).toHaveBeenLastCalledWith(picture(2));
  });

  it("asks nothing more once stopped", async () => {
    const { tiles, ask, show, answer } = loader();
    tiles.want(at(0));
    tiles.want(at(9));
    tiles.stop();
    await vi.advanceTimersByTimeAsync(1000);
    await answer(0, picture(1));
    expect(ask).toHaveBeenCalledTimes(1);
    expect(show).toHaveBeenCalledTimes(1);
  });

  it("keeps the pictures of a clip for when its tiles come back", async () => {
    const { tiles, ask, show, answer } = loader();
    tiles.want(at(0));
    await answer(0, picture(1));
    tiles.stop();
    tiles.want(at(0));
    expect(ask).toHaveBeenCalledTimes(1);
    tiles.stop();
    tiles.want(at(3));
    expect(ask).toHaveBeenCalledTimes(2);
    expect(show).toHaveBeenLastCalledWith(picture(1));
    tiles.forget();
    expect(show).toHaveBeenLastCalledWith(null);
    await answer(1, picture(2));
    expect(show).toHaveBeenLastCalledWith(null);
  });

  it("goes on after a picture that could not be read", async () => {
    const show = vi.fn();
    const ask = vi.fn().mockRejectedValueOnce(new Error("no picture")).mockResolvedValueOnce(picture(3));
    const tiles = new LookTileLoader(ask, show);
    tiles.want(at(0));
    await vi.advanceTimersByTimeAsync(0);
    tiles.want(at(1));
    await vi.advanceTimersByTimeAsync(300);
    expect(show).toHaveBeenLastCalledWith(picture(3));
  });
});
