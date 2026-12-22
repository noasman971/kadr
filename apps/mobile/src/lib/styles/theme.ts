// The mobile app has one theme, dark (decision record 0145): the picture stands
// out better, and an editor held in the hand is mostly picture.

/** Marks the page dark, whatever the system's setting. */
export function applyDarkTheme(): void {
  document.documentElement.dataset.theme = "dark";
}
