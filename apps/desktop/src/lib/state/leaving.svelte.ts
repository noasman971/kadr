// Leaving the project, for the home screen or by closing the window. An edit is
// answered before the project is written (decision record 0076): whoever leaves
// waits until it is, and a project that cannot be saved is not left without
// asking the user, who may save it elsewhere, leave without its last changes, or
// stay.

import { listen } from "@tauri-apps/api/event";
import { save } from "@tauri-apps/plugin-dialog";

import { backend } from "../api/backend";
import type { CommandError } from "../api/types";
import { t } from "../i18n/i18n.svelte";
import { editor } from "./editor.svelte";
import { type DescribedError, describeError } from "./errors";

/** The event the back end sends when it keeps the window open (`window_closing.rs`). */
const CLOSE_REFUSED_EVENT = "window-close-refused";

/** What the user was doing when the last changes could not be saved. */
export type Destination = "home" | "closeWindow";

/** The question asked then (`UnsavedProjectDialog.svelte`). */
export interface UnsavedQuestion {
  destination: Destination;
  /** Why the project could not be saved. */
  failure: DescribedError;
}

class Leaving {
  /** The question on screen, or `null`. */
  question = $state<UnsavedQuestion | null>(null);
  /** A second click while the disk is slow to answer adds nothing. */
  private isUnderWay = false;

  constructor() {
    // Closed, or replaced by Claude: there is nothing left to ask.
    editor.onProjectLeft(() => (this.question = null));
  }

  /** Listens to the window kept open; returns how to stop. */
  async listen(): Promise<() => void> {
    return listen<CommandError>(CLOSE_REFUSED_EVENT, (event) => this.ask("closeWindow", event.payload));
  }

  /** Goes back to the home screen once the project is saved. */
  goHome(): Promise<void> {
    return this.leaveFor("home", false);
  }

  /** Leaves as asked, without the changes that could not be saved. */
  async leaveWithoutSaving(): Promise<void> {
    if (this.question) {
      await this.leaveFor(this.question.destination, true);
    }
  }

  /** Saves the project in a file the user chooses, then leaves as asked. */
  async saveElsewhereAndLeave(): Promise<void> {
    const destination = this.question?.destination;
    const view = editor.view;
    if (!destination || !view) {
      return;
    }
    const filePath = await save({
      title: t("dialog.saveProject"),
      defaultPath: `${view.name}.kadr`,
      filters: [{ name: t("dialog.kadrProjects"), extensions: ["kadr"] }],
    });
    // Claude may have opened another project while the user was choosing.
    if (typeof filePath !== "string" || editor.shownOpeningIdentity() !== view.openingIdentity) {
      return;
    }
    try {
      editor.acceptView(await backend.saveProjectAs(filePath));
    } catch (error) {
      this.ask(destination, error);
      return;
    }
    await this.leaveFor(destination, false);
  }

  /** Goes on editing. */
  stay(): void {
    this.question = null;
  }

  private ask(destination: Destination, error: unknown): void {
    this.question = { destination, failure: describeError(error) };
  }

  private async leaveFor(destination: Destination, leavesUnsaved: boolean): Promise<void> {
    if (this.isUnderWay) {
      return;
    }
    this.isUnderWay = true;
    this.question = null;
    try {
      if (destination === "home") {
        await editor.closeProject(leavesUnsaved);
      } else {
        // Asked again if it cannot close after all (`CLOSE_REFUSED_EVENT`).
        await backend.closeWindow(leavesUnsaved);
      }
    } catch (error) {
      this.ask(destination, error);
    } finally {
      this.isUnderWay = false;
    }
  }
}

export const leaving = new Leaving();
