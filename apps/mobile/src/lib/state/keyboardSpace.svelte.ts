// How much of the screen the phone's keyboard covers (decision record 0155).
// Android's web view does not make the page smaller: only its *visual
// viewport* shrinks, and it may slide the page up to show the field, taking
// the preview away. A sheet with a field stands on the keyboard instead, and
// the editor slides back down.
// Web views before version 139 say nothing at all of the keyboard: its height
// then comes from Android (`screenEdges.ts`).

import { keyboardHeight, onScreenEdgesChange } from "./screenEdges";

/** The least a keyboard takes, in CSS pixels: less is a bar of the browser. */
const SMALLEST_KEYBOARD = 120;

export interface KeyboardSpace {
  isUp: boolean;
  /** How much of the page's bottom is behind it, in CSS pixels. */
  covers: number;
  /** How far the web view slid the page up, in CSS pixels. */
  slidBy: number;
}

const NO_KEYBOARD: KeyboardSpace = { isUp: false, covers: 0, slidBy: 0 };

export const keyboardSpace = $state<KeyboardSpace>({ ...NO_KEYBOARD });

/**
 * What the keyboard takes of a page `pageHeight` tall, `fullHeight` without
 * it: a web view that does resize the page has already made room. `reported`
 * is the keyboard's height as Android gives it, for a web view that does not
 * shrink what is visible.
 */
export function keyboardSpaceOf(
  fullHeight: number,
  pageHeight: number,
  visible: { height: number; offsetTop: number },
  reported = 0,
): KeyboardSpace {
  const taken = Math.max(fullHeight - visible.height, reported);
  if (taken < SMALLEST_KEYBOARD) {
    return NO_KEYBOARD;
  }
  return { isUp: true, covers: Math.max(0, Math.round(pageHeight - (fullHeight - taken))), slidBy: Math.max(0, Math.round(visible.offsetTop)) };
}

export interface PageSize {
  width: number;
  height: number;
}

/**
 * The page's size without the keyboard: `full` was it until now, the page
 * measures `page`, and `reported` is the keyboard's height as Android gives it.
 * A page of another width was turned, or its phone folded: its old height says
 * nothing any more, and taken for the full one, what the page lost would look
 * like a keyboard. The same width shorter is a page made room in, under the
 * keyboard, or a share of the screen, without it.
 */
export function fullPageSize(full: PageSize, page: PageSize, reported: number): PageSize {
  const isSamePageUnderKeyboard = reported > 0 && page.width === full.width;
  return isSamePageUnderKeyboard && page.height < full.height ? full : page;
}

/** Follows the keyboard until the function answered is called; started with the keyboard down. */
export function followKeyboard(): () => void {
  const viewport = window.visualViewport;
  if (!viewport) {
    return () => undefined;
  }
  const pageSize = (): PageSize => ({ width: window.innerWidth, height: window.innerHeight });
  let full = pageSize();
  const measure = (): void => {
    const page = pageSize();
    const reported = keyboardHeight();
    full = fullPageSize(full, page, reported);
    Object.assign(keyboardSpace, keyboardSpaceOf(full.height, page.height, viewport, reported));
  };
  viewport.addEventListener("resize", measure);
  viewport.addEventListener("scroll", measure);
  const stopFollowingEdges = onScreenEdgesChange(measure);
  return () => {
    stopFollowingEdges();
    viewport.removeEventListener("resize", measure);
    viewport.removeEventListener("scroll", measure);
    Object.assign(keyboardSpace, NO_KEYBOARD);
  };
}
