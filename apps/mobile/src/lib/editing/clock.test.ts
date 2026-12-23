import { describe, expect, it } from "vitest";

import { TICKS_PER_SECOND } from "$desktop/time/ticks";

import { clockOf } from "./clock";

describe("the transport row's times", () => {
  it("count minutes and seconds, and hours when there are some", () => {
    expect(clockOf(0)).toBe("0:00");
    expect(clockOf(7.9 * TICKS_PER_SECOND)).toBe("0:07");
    expect(clockOf(760 * TICKS_PER_SECOND)).toBe("12:40");
    expect(clockOf(3723 * TICKS_PER_SECOND)).toBe("1:02:03");
  });
});
