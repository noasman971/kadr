// Whether the project is on the disk. The back end answers a change before its
// file is written (decision record 0076), so a view only knows about the saves
// before it: after each view, this module waits for the save to end, and the
// top bar never goes on saying "Saved" when it was not. The same answer says
// whether a file the view shows was lost or found since, which no view waits for.

import { backend } from "../api/backend";
import { editor } from "./editor.svelte";

class SaveState {
  /** Why the project shown could not be saved, or `null`. */
  failure = $state<string | null>(null);

  private isFollowing = false;
  /** A view came while a save was waited for: wait for the one after it too. */
  private hasMoreToFollow = false;

  constructor() {
    editor.onViewChanged((view) => {
      this.failure = view.saveFailure;
      void this.follow();
    });
  }

  private async follow(): Promise<void> {
    if (this.isFollowing) {
      this.hasMoreToFollow = true;
      return;
    }
    this.isFollowing = true;
    do {
      this.hasMoreToFollow = false;
      // Not told how it ended: the next view says it.
      const outcome = await backend.waitUntilSaved().catch(() => null);
      if (outcome && outcome.openingIdentity === editor.shownOpeningIdentity()) {
        this.failure = outcome.saveFailure;
        if (outcome.missingFilesChanged) {
          void editor.refreshView();
        }
      }
    } while (this.hasMoreToFollow);
    this.isFollowing = false;
  }
}

export const saveState = new SaveState();
