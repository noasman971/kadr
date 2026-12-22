// What the title inspector offers: the text templates and Kadr's fonts
// (decision record 0155), the named title styles (Kadr's built-in looks and
// those the user saved, kept in the app's settings, not in projects, decision
// record 0091), and which faces the fonts have.

import { backend } from "../api/backend";
import type { FontFacesView, TextLibraryView, TitleStylesView } from "../api/types";
import { quoted, t } from "../i18n/i18n.svelte";
import { editor } from "./editor.svelte";
import { toasts } from "./toasts.svelte";

class TitleStyles {
  /** The styles on offer; `null` until first read. */
  view: TitleStylesView | null = $state(null);
  /** The templates and fonts that are part of Kadr; `null` until read. */
  library: TextLibraryView | null = $state(null);
  /** The computer's own fonts; `null` until read. */
  installedFonts: string[] | null = $state(null);
  /** Which faces each font has, by family (lower case), once asked. */
  fontFaces: Record<string, FontFacesView> = $state({});

  /** Reads the templates and the fonts, once: they do not change while Kadr runs. */
  async load(): Promise<void> {
    if (this.library === null) {
      try {
        this.library = await backend.textLibrary();
      } catch (error) {
        editor.showError(error);
      }
    }
    if (this.installedFonts === null) {
      try {
        this.installedFonts = await backend.installedFonts();
      } catch {
        // Kadr's own fonts are enough.
      }
    }
  }

  /** Reads the styles again (another window, or Claude, may have changed them). */
  async refresh(): Promise<void> {
    try {
      this.view = await backend.listTitleStyles();
    } catch (error) {
      editor.showError(error);
    }
  }

  /**
   * Gives title `clipId` the look of the style `name` (one undo step), in the
   * project of `openingIdentity` only.
   */
  async apply(clipId: number, name: string, openingIdentity: number | null): Promise<void> {
    await editor.applyTitleStyle(clipId, name, openingIdentity);
  }

  /**
   * Saves the look title `clipId` has, once the changes asked before are
   * applied, under `name`. Returns whether it was saved.
   */
  async save(clipId: number, name: string, openingIdentity: number | null): Promise<boolean> {
    const response = await editor.saveTitleStyle(clipId, name, openingIdentity);
    if (!response) {
      return false;
    }
    this.view = response.styles;
    toasts.show({
      tone: "success",
      message: t(response.replaced ? "titleStyle.replaced" : "titleStyle.saved", { name: quoted(name.trim()) }),
    });
    return true;
  }

  /** Deletes the saved style `name`. */
  async delete(name: string): Promise<void> {
    try {
      this.view = await backend.deleteTitleStyle(name);
      toasts.show({ tone: "info", message: t("titleStyle.deleted", { name: quoted(name) }) });
    } catch (error) {
      editor.showError(error);
      await this.refresh();
    }
  }

  /** Which faces `family` has, asked once per family. */
  async loadFontFaces(family: string): Promise<void> {
    const key = family.trim().toLowerCase();
    if (key === "" || key in this.fontFaces) {
      return;
    }
    try {
      const faces = await backend.fontFaces(family);
      this.fontFaces = { ...this.fontFaces, [key]: faces };
    } catch {
      // Only a hint: without it, nothing is said about the faces.
    }
  }

  /** The faces of `family`, if known. */
  facesOf(family: string): FontFacesView | null {
    return this.fontFaces[family.trim().toLowerCase()] ?? null;
  }
}

export const titleStyles = new TitleStyles();
