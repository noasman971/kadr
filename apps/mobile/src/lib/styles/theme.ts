// Light and dark themes follow the system's setting, live.

const DARK_SCHEME_QUERY = "(prefers-color-scheme: dark)";

/** Sets `data-theme` on `<html>` from the system's choice, and keeps it in step. */
export function followSystemTheme(): void {
  const query = window.matchMedia(DARK_SCHEME_QUERY);
  const apply = () => {
    document.documentElement.dataset.theme = query.matches ? "dark" : "light";
  };
  apply();
  query.addEventListener("change", apply);
}
