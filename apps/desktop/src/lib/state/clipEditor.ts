// What an inspector section's edits need of an editor: the desktop's
// (`editor.svelte.ts`), or the phone's, which reuses the same edits with its
// own editor (decision records 0150 and 0151). A plain file without packages,
// so that the phone imports it without the desktop's state.

import type { ClipView, EditRequest } from "../api/types";

export interface ClipEditor {
  /** Sends `request` for the project opened as `openingIdentity`. */
  edit(request: EditRequest, openingIdentity: number | null): Promise<unknown>;
  /** Clip `clipId` of the project shown, when it is the one opened as `openingIdentity`. */
  clipOfOpening(openingIdentity: number | null, clipId: number): ClipView | undefined;
}
