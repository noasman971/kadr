import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type { RgbaPicture } from "../api/binaryMessages";
import type { ClipView, ColorLutView, CopiedSetting, ProjectView } from "../api/types";
import { englishMessages as en } from "../i18n/messages.en";
import { frenchMessages as fr } from "../i18n/messages.fr";
import { LookTileLoader, lookTilesWanted, type LookTilesWanted } from "./lookTiles";
import {
  LOOK_TILES,
  chosenTileOf,
  copiedMessageKey,
  hasSeveralPictureTracks,
  isLookMissing,
  lookNameKey,
  lookTileProportion,
  readyLookOf,
} from "./readyLooks";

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
    const proportion = (width: number, height: number, crop: object = {}) =>
      lookTileProportion(
        { media: [{ id: 4, width, height }] } as unknown as ProjectView,
        { mediaId: 4, crop: { left: 0, top: 0, right: 0, bottom: 0, ...crop } } as unknown as ClipView,
      );
    expect(proportion(1600, 1200)).toBeCloseTo(4 / 3);
    expect(proportion(1920, 1080)).toBeCloseTo(4 / 3);
    expect(proportion(1080, 1920)).toBeCloseTo(3 / 4);
    expect(proportion(2000, 1000, { left: 0.25, right: 0.25 })).toBe(1);
  });
});

describe("on every clip", () => {
  it("says what was given, or that nothing had to change", () => {
    const said = (setting: CopiedSetting, clipCount: number, changedClipCount: number) =>
      copiedMessageKey({ type: "settingsCopied", setting, clipCount, changedClipCount });
    expect(said("look", 1, 1)).toBe("looks.copied.look.one");
    expect(said("color", 4, 2)).toBe("looks.copied.color.many");
    expect(said("background", 4, 0)).toBe("looks.copied.background.already");
  });

  it("is of one track when several show videos or pictures", () => {
    const track = (...kinds: string[]) => ({ clips: kinds.map((kind) => ({ kind })) });
    const view = (...tracks: unknown[]) => ({ tracks }) as unknown as ProjectView;
    expect(hasSeveralPictureTracks(view(track("text"), track("video", "image"), track("audio")))).toBe(false);
    expect(hasSeveralPictureTracks(view(track("image"), track("video")))).toBe(true);
    expect(hasSeveralPictureTracks(null)).toBe(false);
  });
});

describe("what the tiles show", () => {
  const clip = (changes: object = {}) =>
    ({ id: 2, kind: "video", startTicks: 100, durationTicks: 50, colorLut: null, trackedBlurs: [], ...changes }) as unknown as ClipView;
  const wanted = (revision: number, changes?: object, playheadTicks = 120) =>
    lookTilesWanted({ openingIdentity: 7, revision } as ProjectView, clip(changes), playheadTicks);

  it("does not change with the look, nor with another clip", () => {
    expect(wanted(2, { colorLut: lut("C:/looks/film.cube") })).toEqual(wanted(1));
    expect(wanted(2, { crop: { left: 0.1 } })).not.toEqual(wanted(1));
  });

  it("changes with the project when a blur hides something: the view does not say where", () => {
    // The box placed by hand on this frame was moved: the clip's view is the same.
    const trackedBlurs = [{ handPlacedBoxes: [{ timeTicks: 120 }] }];
    expect(wanted(2, { trackedBlurs })).not.toEqual(wanted(1, { trackedBlurs }));
  });

  it("is the same picture at any moment for a photo and a held frame, and never off the clip", () => {
    for (const kind of ["image", "freezeFrame"]) {
      expect(wanted(1, { kind }, 140)).toEqual(wanted(1, { kind }, 120));
    }
    expect(wanted(1, {}, 140).timeTicks).toBe(140);
    expect(wanted(1, {}, 0).timeTicks).toBe(100);
    expect(wanted(1, {}, 900).timeTicks).toBe(149);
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

  it("shows what it asked although the playhead went on, unless the clip changed", async () => {
    const { tiles, ask, show, answer } = loader();
    tiles.want(at(0));
    tiles.want(at(5));
    await answer(0, picture(1));
    expect(show).toHaveBeenLastCalledWith(picture(1));
    await vi.advanceTimersByTimeAsync(300);
    expect(ask).toHaveBeenLastCalledWith(at(5));
    // A blur added meanwhile: these pictures lack it.
    tiles.want({ ...at(5), pictureKey: "blurred" });
    await answer(1, picture(2));
    expect(show).toHaveBeenLastCalledWith(picture(1));
  });

  it("says when a clip's first pictures are on their way, and that none come after a failure", async () => {
    const coming: boolean[] = [];
    const ask = vi.fn().mockResolvedValueOnce(picture(1)).mockResolvedValueOnce(picture(2)).mockRejectedValueOnce(new Error("no picture"));
    const tiles = new LookTileLoader(ask, () => {}, (areComing) => coming.push(areComing));
    tiles.want(at(0));
    expect(coming).toEqual([true]);
    await vi.advanceTimersByTimeAsync(0);
    expect(coming.at(-1)).toBe(false);
    // The pictures there stay until the next ones.
    tiles.want(at(1));
    await vi.advanceTimersByTimeAsync(300);
    expect(coming.filter(Boolean)).toHaveLength(1);
    tiles.want(at(0, 2));
    expect(coming.at(-1)).toBe(true);
    await vi.advanceTimersByTimeAsync(0);
    expect(coming.at(-1)).toBe(false);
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
