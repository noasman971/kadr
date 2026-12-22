import { describe, expect, it } from "vitest";

import { savedWhen } from "./savedWhen";

describe("when a project was saved", () => {
  const now = new Date(2026, 11, 22, 9, 0).getTime();

  it("counts days, not hours", () => {
    expect(savedWhen(new Date(2026, 11, 22, 0, 5).getTime(), now, "en")).toBe("Today");
    expect(savedWhen(new Date(2026, 11, 21, 23, 55).getTime(), now, "en")).toBe("Yesterday");
    expect(savedWhen(new Date(2026, 11, 19, 12, 0).getTime(), now, "en")).toBe("3 days ago");
  });

  it("gives the date a week later, and nothing when it is not known", () => {
    expect(savedWhen(new Date(2026, 11, 10).getTime(), now, "en")).toBe("Dec 10, 2026");
    expect(savedWhen(0, now, "en")).toBe("");
  });

  it("is never in the future, with a clock set back", () => {
    expect(savedWhen(now + 3 * 86_400_000, now, "en")).toBe("Today");
  });
});
