// The chroma key's eyedropper (docs/ux.md, "Key out a green screen"): the
// inspector turns it on for a clip, the preview then takes one click on the
// picture, the back end reads the clip's own colour there (5 × 5 pixels of its
// source picture, before any key), and the clip's key takes that colour as one
// undo step. Escape, selecting another clip or leaving the project turns it
// off.

import { backend } from "../api/backend";
import { t } from "../i18n/i18n.svelte";
import { editor } from "./editor.svelte";
import { describeError } from "./errors";
import { toasts } from "./toasts.svelte";

class KeyColorPicker {
  /** The clip whose key colour the next click on the preview picks, or `null`. */
  clipId = $state<number | null>(null);
  /** The project that clip belongs to: Claude may open another one meanwhile. */
  private openingIdentity: number | null = null;

  readonly isActive = $derived(this.clipId !== null);

  constructor() {
    editor.onProjectLeft(() => this.cancel());
  }

  /** Waits for a click on the preview to pick clip `clipId`'s key colour. */
  start(clipId: number, openingIdentity: number | null): void {
    this.clipId = clipId;
    this.openingIdentity = openingIdentity;
  }

  cancel(): void {
    this.clipId = null;
  }

  /**
   * Reads the clip's colour at (`sourceX`, `sourceY`), in its source picture's
   * pixels, at `timeTicks`, and makes it the key colour (adding the key if the
   * clip has none).
   */
  async pick(sourceX: number, sourceY: number, timeTicks: number): Promise<void> {
    const clipId = this.clipId;
    const openingIdentity = this.openingIdentity;
    this.cancel();
    if (clipId === null) {
      return;
    }
    try {
      const keyColor = await backend.pickClipColor(clipId, timeTicks, sourceX, sourceY);
      // The clip may have been deleted, or the project replaced, meanwhile.
      if (editor.clipOfOpening(openingIdentity, clipId)) {
        await editor.edit({ type: "setClipChromaKey", clipId, changes: { keyColor } }, openingIdentity);
      }
    } catch (error) {
      const described = describeError(error);
      toasts.show({ tone: "error", message: t("chromaKey.pickFailed"), details: described.details });
    }
  }
}

export const keyColorPicker = new KeyColorPicker();
