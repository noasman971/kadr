// The room a sheet leaves to the keyboard (decision record 0155).

import { afterEach, describe, expect, it, vi } from "vitest";

import { followKeyboard, fullPageSize, keyboardSpace, keyboardSpaceOf } from "./keyboardSpace.svelte";
import { followScreenEdges } from "./screenEdges";

describe("the keyboard's space", () => {
  it("is nothing while the whole page shows, or but for a browser's bar", () => {
    expect(keyboardSpaceOf(915, 915, { height: 915, offsetTop: 0 }).isUp).toBe(false);
    expect(keyboardSpaceOf(915, 915, { height: 859, offsetTop: 0 }).isUp).toBe(false);
  });

  it("is what the visual viewport lost, slid or not", () => {
    expect(keyboardSpaceOf(915, 915, { height: 579, offsetTop: 0 })).toEqual({ isUp: true, covers: 336, slidBy: 0 });
    expect(keyboardSpaceOf(915, 915, { height: 579, offsetTop: 336 })).toEqual({ isUp: true, covers: 336, slidBy: 336 });
  });

  it("covers nothing of a page already made smaller", () => {
    expect(keyboardSpaceOf(915, 579, { height: 579, offsetTop: 0 })).toEqual({ isUp: true, covers: 0, slidBy: 0 });
  });

  it("is what Android says when the web view says nothing of its keyboard", () => {
    expect(keyboardSpaceOf(915, 915, { height: 915, offsetTop: 0 }, 336)).toEqual({ isUp: true, covers: 336, slidBy: 0 });
    // Said twice, it counts once.
    expect(keyboardSpaceOf(915, 915, { height: 579, offsetTop: 0 }, 336)).toEqual({ isUp: true, covers: 336, slidBy: 0 });
    expect(keyboardSpaceOf(915, 579, { height: 579, offsetTop: 0 }, 336)).toEqual({ isUp: true, covers: 0, slidBy: 0 });
  });
});

describe("the page's full height", () => {
  const upright = { width: 412, height: 915 };
  const turned = { width: 915, height: 412 };

  it("stays the one before the keyboard, whether the page makes room for it or not", () => {
    expect(fullPageSize(upright, upright, 336)).toEqual(upright);
    expect(fullPageSize(upright, { width: 412, height: 579 }, 336)).toEqual(upright);
  });

  it("is another one once the phone is turned or folded, the keyboard up or down", () => {
    expect(fullPageSize(upright, turned, 0)).toEqual(turned);
    expect(fullPageSize(upright, turned, 210)).toEqual(turned);
    expect(fullPageSize({ width: 673, height: 841 }, { width: 360, height: 800 }, 0)).toEqual({ width: 360, height: 800 });
  });

  it("is the shorter page's when the app is given a share of the screen", () => {
    expect(fullPageSize(upright, { width: 412, height: 450 }, 0)).toEqual({ width: 412, height: 450 });
  });
});

describe("following the keyboard", () => {
  afterEach(() => {
    vi.unstubAllGlobals();
  });

  /** A phone whose web view says nothing of its keyboard, told what Android gives. */
  function phone() {
    const viewport = Object.assign(new EventTarget(), { height: 915, offsetTop: 0 });
    const heights = { text: "52 24 0" };
    const page = {
      innerWidth: 412,
      innerHeight: 915,
      visualViewport: viewport,
      KadrScreenEdges: { heights: () => heights.text },
      kadrScreenEdgesChanged: undefined as (() => void) | undefined,
    };
    const setProperty = vi.fn();
    vi.stubGlobal("window", page);
    vi.stubGlobal("document", { documentElement: { style: { setProperty } } });
    followScreenEdges();
    return {
      setProperty,
      androidSays(text: string) {
        heights.text = text;
        page.kadrScreenEdgesChanged?.();
      },
      resize(width: number, height: number) {
        Object.assign(page, { innerWidth: width, innerHeight: height });
        viewport.height = height;
        viewport.dispatchEvent(new Event("resize"));
      },
    };
  }

  it("sees no keyboard in a phone turned or folded while the sheet is open", () => {
    const turnedPhone = phone();
    const stop = followKeyboard();
    turnedPhone.androidSays("52 24 336");
    expect(keyboardSpace).toEqual({ isUp: true, covers: 336, slidBy: 0 });
    turnedPhone.androidSays("52 24 0");
    expect(keyboardSpace.isUp).toBe(false);

    // Whichever comes first, the page's new size or the bars' new heights.
    turnedPhone.resize(915, 412);
    expect(keyboardSpace.isUp).toBe(false);
    turnedPhone.androidSays("24 24 0");
    expect(turnedPhone.setProperty).toHaveBeenCalledWith("--system-bar-top", "24px");
    expect(keyboardSpace.isUp).toBe(false);

    // The keyboard's own height is right there, and once turned back.
    turnedPhone.androidSays("24 24 210");
    expect(keyboardSpace.covers).toBe(210);
    turnedPhone.resize(412, 915);
    turnedPhone.androidSays("52 24 336");
    expect(keyboardSpace).toEqual({ isUp: true, covers: 336, slidBy: 0 });
    stop();
    expect(keyboardSpace.isUp).toBe(false);
  });
});
