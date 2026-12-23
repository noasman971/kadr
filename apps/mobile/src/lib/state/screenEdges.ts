// How much of the page the system covers, as Android gives it
// (`ScreenEdges.kt`): the status bar, the navigation bar and the keyboard. A
// web view gives a page its safe areas only since version 136, and its keyboard
// since 139; the style sheet and `keyboardSpace` take the larger of what the
// web view and Android say. On a computer nothing is covered.

/** What `MainActivity.kt` gives the page. */
export interface ScreenEdges {
  /** Status bar, navigation bar and keyboard, in CSS pixels: "38 24 0". */
  heights(): string;
}

declare global {
  interface Window {
    KadrScreenEdges?: ScreenEdges;
    /** Android calls it when the bars or the keyboard change. */
    kadrScreenEdgesChanged?: () => void;
  }
}

export interface EdgeHeights {
  top: number;
  bottom: number;
  keyboard: number;
}

/** Reads what Android answers; anything unreadable counts as nothing covered. */
export function parseEdgeHeights(text: string | undefined): EdgeHeights {
  const [top, bottom, keyboard] = (text ?? "").split(" ").map(Number);
  const known = (height: number | undefined): number => (height !== undefined && height > 0 ? height : 0);
  return { top: known(top), bottom: known(bottom), keyboard: known(keyboard) };
}

const listeners = new Set<() => void>();

const edgeHeights = (): EdgeHeights => parseEdgeHeights(window.KadrScreenEdges?.heights());

/** The keyboard's height, with the navigation bar under it; 0 when it is down or unknown. */
export function keyboardHeight(): number {
  return edgeHeights().keyboard;
}

/** Calls `listener` when the bars or the keyboard change, until the function answered is called. */
export function onScreenEdgesChange(listener: () => void): () => void {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

/** Gives the style sheet the bars' heights (`--safe-top`, `--safe-bottom`), now and at each change. */
export function followScreenEdges(): void {
  const apply = (): void => {
    const { top, bottom } = edgeHeights();
    document.documentElement.style.setProperty("--system-bar-top", `${top}px`);
    document.documentElement.style.setProperty("--system-bar-bottom", `${bottom}px`);
    listeners.forEach((listener) => listener());
  };
  window.kadrScreenEdgesChanged = apply;
  apply();
}
