// How long a notice of the editor ("Undone: …", "Blur added") stays on the
// screen before it fades. An analysis can end, or files be copied, while the
// user is in another app: the page's timers go on there, so the moment only
// counts while Kadr is seen.

/** How long a notice is shown, in milliseconds. */
export const NOTICE_MILLISECONDS = 2500;
/** The same for a notice that offers to undo: read, then reached with a finger. */
export const NOTICE_WITH_UNDO_MILLISECONDS = 6000;

/** What is asked of the page: whether it is seen, and when that changes. */
export type SeenPage = Pick<Document, "hidden" | "addEventListener" | "removeEventListener">;

/**
 * Calls `fade` once `page` has been seen for a whole moment (`milliseconds`)
 * without a break, and once only. The answer gives it up.
 */
export function onceRead(fade: () => void, page: SeenPage, milliseconds = NOTICE_MILLISECONDS): () => void {
  let timer: ReturnType<typeof setTimeout> | undefined;
  const count = () => {
    clearTimeout(timer);
    timer = page.hidden ? undefined : setTimeout(end, milliseconds);
  };
  const giveUp = () => {
    clearTimeout(timer);
    page.removeEventListener("visibilitychange", count);
  };
  const end = () => {
    giveUp();
    fade();
  };
  page.addEventListener("visibilitychange", count);
  count();
  return giveUp;
}
