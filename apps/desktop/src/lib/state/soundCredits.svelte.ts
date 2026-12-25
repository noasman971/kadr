// The credits owed for the sounds the project plays (docs/ux.md, "Music and sounds"):
// read from the back end, which keeps one beside each sound file, and copied by
// the *Sounds* tab and the export window.

import { backend } from "../api/backend";
import { editor } from "./editor.svelte";

/** How long the button says that the credits are copied. */
const COPIED_NOTICE_IN_MILLISECONDS = 2500;

class SoundCredits {
  /** What to paste under the video; `null` when nothing is owed. */
  text = $state<string | null>(null);
  hasJustBeenCopied = $state(false);

  /** Numbers the questions: an older answer never replaces a newer one. */
  private questionNumber = 0;

  constructor() {
    editor.onProjectLeft(() => {
      this.questionNumber += 1;
      this.text = null;
    });
  }

  /** Asks again what the project shown owes. */
  async refresh(): Promise<void> {
    const openingIdentity = editor.shownOpeningIdentity();
    this.questionNumber += 1;
    const questionNumber = this.questionNumber;
    if (openingIdentity === null) {
      return;
    }
    try {
      const credits = await backend.projectSoundCredits(openingIdentity);
      if (questionNumber === this.questionNumber) {
        this.text = credits.text;
      }
    } catch {
      // Another project was opened meanwhile: its own question follows.
    }
  }

  /** Copies `text`: these credits, or those of an exported file. */
  async copy(text: string): Promise<void> {
    try {
      await navigator.clipboard.writeText(text);
      this.hasJustBeenCopied = true;
      setTimeout(() => (this.hasJustBeenCopied = false), COPIED_NOTICE_IN_MILLISECONDS);
    } catch (error) {
      editor.showError(error);
    }
  }
}

export const soundCredits = new SoundCredits();
