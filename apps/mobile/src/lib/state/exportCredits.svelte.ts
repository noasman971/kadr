// The credits owed for the sounds of an exported file (decision record 0156): asked
// when the export starts, so that they are those of what it writes, and
// copied from the export sheet once it is done.

import * as backend from "../api/editorBackend";
import type { MobileExportFormat } from "../api/editorBackend";

/** How long the button says that the credits are copied. */
const COPIED_NOTICE_IN_MILLISECONDS = 2500;
/** What plays nothing owes no credit. */
const FORMATS_WITHOUT_SOUND: readonly MobileExportFormat[] = ["gif", "png", "jpeg"];

export class ExportCredits {
  /** What to paste under the video; `null` when nothing is owed. */
  text = $state<string | null>(null);
  hasJustBeenCopied = $state(false);
  /** The page could not copy the text: it is shown, for a finger to copy it. */
  isToBeCopiedByHand = $state(false);

  /** Numbers the questions: an older answer never replaces a newer one. */
  private questionNumber = 0;

  /** Asks whom a `format` file of the project `openingIdentity` owes a credit; never fails. */
  async ask(openingIdentity: number | null, format: MobileExportFormat): Promise<void> {
    this.forget();
    const questionNumber = this.questionNumber;
    if (openingIdentity === null || FORMATS_WITHOUT_SOUND.includes(format)) {
      return;
    }
    const credits = await backend.projectSoundCredits(openingIdentity).catch(() => null);
    if (credits && questionNumber === this.questionNumber) {
      this.text = credits.text;
    }
  }

  /** The export was dismissed, or another starts. */
  forget(): void {
    this.questionNumber += 1;
    this.text = null;
    this.hasJustBeenCopied = false;
    this.isToBeCopiedByHand = false;
  }

  /** Copies the credits, to paste under the video. */
  async copy(): Promise<void> {
    if (this.text === null) {
      return;
    }
    const isCopied = await copyText(this.text);
    this.isToBeCopiedByHand = !isCopied;
    if (isCopied) {
      this.hasJustBeenCopied = true;
      setTimeout(() => (this.hasJustBeenCopied = false), COPIED_NOTICE_IN_MILLISECONDS);
    }
  }
}

/**
 * Copies `text`; answers whether it could. The page's old *copy* command, run in
 * the tap's own task, needs no permission; the clipboard's own interface may ask
 * for one, which a web view has nobody to ask, and is only tried after.
 */
async function copyText(text: string): Promise<boolean> {
  const field = document.createElement("textarea");
  field.value = text;
  field.readOnly = true;
  field.style.position = "fixed";
  field.style.opacity = "0";
  document.body.append(field);
  field.select();
  const isCopied = document.execCommand("copy");
  field.remove();
  if (isCopied) {
    return true;
  }
  try {
    await navigator.clipboard.writeText(text);
    return true;
  } catch {
    return false;
  }
}
