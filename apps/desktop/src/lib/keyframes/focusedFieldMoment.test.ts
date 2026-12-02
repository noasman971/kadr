import { describe, expect, it } from "vitest";

import { TICKS_PER_SECOND } from "../time/ticks";
import { FocusedFieldMoment } from "./focusedFieldMoment";

const SECOND = TICKS_PER_SECOND;

describe("the moment an animated field's value is for", () => {
  it("is the playhead when the field took the focus, even once a click moved it", () => {
    let playheadTicks = 1 * SECOND;
    const moment = new FocusedFieldMoment(() => playheadTicks);

    moment.noteFocus();
    // The user types 40, then clicks the keyframe lane at 1.5 s: the lane seeks
    // on pointerdown, before the field loses the focus and sends the value.
    playheadTicks = 1.5 * SECOND;
    expect(moment.timeTicks()).toBe(1 * SECOND);
  });

  it("is the playhead without the focus", () => {
    let playheadTicks = 2 * SECOND;
    const moment = new FocusedFieldMoment(() => playheadTicks);
    expect(moment.timeTicks()).toBe(2 * SECOND);

    moment.noteFocus();
    moment.noteFocusLost();
    // Dragging the label afterwards changes the value at the playhead.
    playheadTicks = 3 * SECOND;
    expect(moment.timeTicks()).toBe(3 * SECOND);
  });
});
