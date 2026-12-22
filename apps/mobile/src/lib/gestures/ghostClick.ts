/**
 * The click a phone sends after a finger lifts, to whatever is under the
 * finger by then. When the lift itself opened a sheet (a clip's menu, a
 * cut's transition, a title's words), that is the sheet: the click pressed
 * one of its buttons (the clip menu's *Replace* opened the photo picker on
 * the emulator) or its backdrop, which closes it at once. A gesture that
 * ends with a tap lets that click die here first.
 */

/** How long after the lift such a click comes, at most. */
export const GHOST_CLICK_MILLISECONDS = 400;

/** How far from the lift such a click lands, at most, in CSS pixels. */
export const GHOST_CLICK_REACH_IN_CSS_PIXELS = 24;

/** Where a finger lifted, in the page's CSS pixels. */
export interface LiftPoint {
  x: number;
  y: number;
}

/**
 * Stops the click that follows a finger lifted at `point`: caught on
 * `target` (the window) before any element sees it, when it comes within
 * `milliseconds` and lands within `GHOST_CLICK_REACH_IN_CSS_PIXELS` of the
 * point. Only one click dies. Answers a function that stops waiting.
 */
export function swallowClickAfterLift(
  target: EventTarget,
  point: LiftPoint,
  milliseconds: number = GHOST_CLICK_MILLISECONDS,
): () => void {
  const swallow = (event: Event): void => {
    const { clientX, clientY } = event as MouseEvent;
    if (Math.hypot(clientX - point.x, clientY - point.y) > GHOST_CLICK_REACH_IN_CSS_PIXELS) {
      return;
    }
    event.preventDefault();
    event.stopPropagation();
    stop();
  };
  const timer = setTimeout(() => stop(), milliseconds);
  function stop(): void {
    clearTimeout(timer);
    target.removeEventListener("click", swallow, { capture: true });
  }
  target.addEventListener("click", swallow, { capture: true });
  return stop;
}
