// The room a sheet leaves to the keyboard (decision record 0155).

import { describe, expect, it } from "vitest";

import { keyboardSpaceOf } from "./keyboardSpace.svelte";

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
