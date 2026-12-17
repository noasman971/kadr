import { describe, expect, it } from "vitest";

import { tabToShow } from "./inspectorTab.svelte";

describe("tabToShow", () => {
  it("keeps the tab last chosen when the clip has it", () => {
    expect(tabToShow(["picture", "sound", "speed", "color", "blur"], "blur")).toBe("blur");
  });

  it("shows the first tab when the clip lacks the one last chosen", () => {
    // A blur was being looked at, then a sound clip is selected.
    expect(tabToShow(["sound", "speed"], "blur")).toBe("sound");
    // A title shows its text first.
    expect(tabToShow(["text", "picture", "transitions"], "color")).toBe("text");
  });

  it("shows no tab for a clip without settings", () => {
    expect(tabToShow([], "picture")).toBeNull();
  });
});
