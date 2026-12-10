import { describe, expect, it } from "vitest";

import { distributionOf, percentileOfSorted, rounded } from "./statistics";

describe("percentileOfSorted", () => {
  it("takes the nearest rank, always one of the values", () => {
    const values = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10];
    expect(percentileOfSorted(values, 0.5)).toBe(5);
    expect(percentileOfSorted(values, 0.95)).toBe(10);
    expect(percentileOfSorted(values, 0)).toBe(1);
    expect(percentileOfSorted([42], 0.95)).toBe(42);
  });

  it("has no answer without values", () => {
    expect(percentileOfSorted([], 0.5)).toBeNaN();
  });
});

describe("distributionOf", () => {
  it("summarises values in any order and ignores missing ones", () => {
    const distribution = distributionOf([30, 10, Number.NaN, 20, 40]);
    expect(distribution).toEqual({ count: 4, p50: 20, p95: 40, max: 40, mean: 25 });
  });

  it("is null without values", () => {
    expect(distributionOf([])).toBeNull();
  });
});

describe("rounded", () => {
  it("keeps two decimals by default", () => {
    expect(rounded(16.66666)).toBe(16.67);
    expect(rounded(16.66666, 0)).toBe(17);
  });
});
