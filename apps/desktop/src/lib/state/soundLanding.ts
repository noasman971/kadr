// What a sound that lands seconds after it was asked for must respect: the user
// may be typing in the inspector or cutting clips by then.

import { blurTool } from "./blurTool.svelte";
import { editor } from "./editor.svelte";
import { keyColorPicker } from "./keyColorPicker.svelte";

/** Notices about sounds replace each other. */
export const SOUNDS_TOAST_GROUP = "sounds";
/** The attribute of the *Sounds* tab: what has the focus in it follows the sound asked for. */
export const SOUNDS_TAB_SELECTOR = "[data-sounds-tab]";

/**
 * Whether the user did nothing but wait for the sound since `selectionBefore`:
 * selecting it would otherwise close the field being typed in, whose next
 * letters would become shortcuts, or the tool being used on another clip.
 */
export function isStillFollowed(selectionBefore: readonly number[]): boolean {
  const focused = document.activeElement;
  const hasFocusElsewhere =
    focused !== null && focused !== document.body && focused.closest(SOUNDS_TAB_SELECTOR) === null;
  const selection = editor.selectedClipIds;
  return (
    !hasFocusElsewhere &&
    !blurTool.isActive &&
    !keyColorPicker.isActive &&
    selection.length === selectionBefore.length &&
    selection.every((clipId, index) => clipId === selectionBefore[index])
  );
}
