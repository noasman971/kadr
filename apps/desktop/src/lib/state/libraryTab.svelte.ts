// Which tab of the library is shown: a link pasted anywhere in the editor opens
// the *Sounds* one.

export type LibraryTab = "media" | "sounds" | "text" | "transitions";

class LibraryTabs {
  shown = $state<LibraryTab>("media");
}

export const libraryTabs = new LibraryTabs();
