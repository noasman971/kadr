import { afterEach, describe, expect, it, vi } from "vitest";
import { GHOST_CLICK_MILLISECONDS, swallowClickAfterLift } from "./ghostClick";

/** A click at (x, y), as the page would get it. */
function clickAt(x: number, y: number): Event {
  const event = new Event("click", { bubbles: true, cancelable: true });
  Object.assign(event, { clientX: x, clientY: y });
  return event;
}

/** A page: a window and a button in it, which counts its clicks. */
function page(): { window: EventTarget; button: EventTarget; clicks: () => number } {
  const window = new EventTarget();
  const button = new EventTarget();
  let clicks = 0;
  button.addEventListener("click", () => {
    clicks += 1;
  });
  return { window, button, clicks: () => clicks };
}

/** Sends a click to `button` through `window`'s capture, as a browser does. */
function dispatch(window: EventTarget, button: EventTarget, event: Event): void {
  window.dispatchEvent(event);
  if (!event.defaultPrevented) {
    button.dispatchEvent(event);
  }
}

describe("swallowClickAfterLift", () => {
  afterEach(() => {
    vi.useRealTimers();
  });

  it("stops the click that lands where the finger lifted, once", () => {
    const { window, button, clicks } = page();
    swallowClickAfterLift(window, { x: 100, y: 600 });
    dispatch(window, button, clickAt(104, 597));
    expect(clicks()).toBe(0);
    dispatch(window, button, clickAt(100, 600));
    expect(clicks()).toBe(1);
  });

  it("lets a click elsewhere through", () => {
    const { window, button, clicks } = page();
    swallowClickAfterLift(window, { x: 100, y: 600 });
    dispatch(window, button, clickAt(300, 200));
    expect(clicks()).toBe(1);
  });

  it("stops waiting after a while", () => {
    vi.useFakeTimers();
    const { window, button, clicks } = page();
    swallowClickAfterLift(window, { x: 100, y: 600 });
    vi.advanceTimersByTime(GHOST_CLICK_MILLISECONDS + 1);
    dispatch(window, button, clickAt(100, 600));
    expect(clicks()).toBe(1);
  });

  it("stops waiting when asked", () => {
    const { window, button, clicks } = page();
    const stop = swallowClickAfterLift(window, { x: 100, y: 600 });
    stop();
    dispatch(window, button, clickAt(100, 600));
    expect(clicks()).toBe(1);
  });
});
