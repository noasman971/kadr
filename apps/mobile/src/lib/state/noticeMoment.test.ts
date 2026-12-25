// A notice fades once it was seen for a moment, not while Kadr is hidden.

import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { NOTICE_MILLISECONDS, NOTICE_WITH_UNDO_MILLISECONDS, onceRead } from "./noticeMoment";

/** A page the test shows and hides. */
class FakePage extends EventTarget {
  hidden = false;

  show(isShown: boolean): void {
    this.hidden = !isShown;
    this.dispatchEvent(new Event("visibilitychange"));
  }
}

describe("a notice", () => {
  beforeEach(() => void vi.useFakeTimers());
  afterEach(() => void vi.useRealTimers());

  it("fades after its moment, once", () => {
    const page = new FakePage();
    const fade = vi.fn();
    onceRead(fade, page);
    vi.advanceTimersByTime(NOTICE_MILLISECONDS - 1);
    expect(fade).not.toHaveBeenCalled();
    vi.advanceTimersByTime(1);
    expect(fade).toHaveBeenCalledOnce();
    page.show(false);
    page.show(true);
    vi.advanceTimersByTime(NOTICE_MILLISECONDS);
    expect(fade).toHaveBeenCalledOnce();
  });

  it("that offers to undo leaves the time to reach it", () => {
    const fade = vi.fn();
    onceRead(fade, new FakePage(), NOTICE_WITH_UNDO_MILLISECONDS);
    vi.advanceTimersByTime(NOTICE_WITH_UNDO_MILLISECONDS - 1);
    expect(fade).not.toHaveBeenCalled();
    vi.advanceTimersByTime(1);
    expect(fade).toHaveBeenCalledOnce();
  });

  it("said while Kadr is hidden waits for the user to come back", () => {
    const page = new FakePage();
    page.show(false);
    const fade = vi.fn();
    onceRead(fade, page);
    vi.advanceTimersByTime(60_000);
    expect(fade).not.toHaveBeenCalled();
    page.show(true);
    vi.advanceTimersByTime(NOTICE_MILLISECONDS - 1);
    expect(fade).not.toHaveBeenCalled();
    vi.advanceTimersByTime(1);
    expect(fade).toHaveBeenCalledOnce();
  });

  it("half read when Kadr is hidden gets its whole moment again, and none once given up", () => {
    const page = new FakePage();
    const fade = vi.fn();
    const giveUp = onceRead(fade, page);
    vi.advanceTimersByTime(NOTICE_MILLISECONDS - 1);
    page.show(false);
    vi.advanceTimersByTime(60_000);
    page.show(true);
    vi.advanceTimersByTime(NOTICE_MILLISECONDS - 1);
    expect(fade).not.toHaveBeenCalled();
    giveUp();
    page.show(true);
    vi.advanceTimersByTime(60_000);
    expect(fade).not.toHaveBeenCalled();
  });
});
