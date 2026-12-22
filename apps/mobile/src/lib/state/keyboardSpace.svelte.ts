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

/** Follows the keyboard until the function answered is called; started with the keyboard down. */
export function followKeyboard(): () => void {
  const viewport = window.visualViewport;
  if (!viewport) {
    return () => undefined;
  }
  const fullHeight = window.innerHeight;
  const measure = (): void => {
    Object.assign(keyboardSpace, keyboardSpaceOf(fullHeight, window.innerHeight, viewport, keyboardHeight()));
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
