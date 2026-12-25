import { describe, expect, it } from "vitest";

import { firstTileWords, tileWords } from "./tileWords";

describe("a tile's words", () => {
  it("go on short lines", () => {
    expect(tileWords("Musée")).toBe("Musée");
    expect(tileWords("Mot écrit à la main")).toBe("Mot écrit\nà la main");
    expect(tileWords("Avant-première")).toBe("Avant-première");
  });

  it("are a title's first ones when it has many", () => {
    expect(firstTileWords("  Bonjour ")).toBe("Bonjour");
    expect(firstTileWords("Un été\nà la mer")).toBe("Un été à\nla mer");
    expect(firstTileWords("Notre voyage en Bretagne avec les enfants")).toBe("Notre\nvoyage en\nBretagne\u2026");
    expect(firstTileWords("  ")).toBe("");
  });
});
