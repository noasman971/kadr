// What a project can be called: the same names as the back end's test
// (`app_folders.rs`, `a_project_is_renamed_unless_the_name_is_taken_or_refused`).

import { describe, expect, it } from "vitest";

import { isProjectName } from "./projectNames";

describe("a project's name", () => {
  it("takes accents, spaces and dots inside, and the spaces around it do not count", () => {
    for (const name of ["Holidays", "  Été 2026 ", "v1.2 final", "日本"]) {
      expect(isProjectName(name), name).toBe(true);
    }
  });

  it("refuses what no file can be called", () => {
    const refused = ["", "   ", "../out", "a/b", "a\\b", "a:b", "a?b", ".hidden", "ends.", "a\nb", "a".repeat(201), "é".repeat(101)];
    for (const name of refused) {
      expect(isProjectName(name), JSON.stringify(name)).toBe(false);
    }
  });
});
