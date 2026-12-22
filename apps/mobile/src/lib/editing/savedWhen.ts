// When a project was last saved, as the home screen says it (decision record
// 0147): "today", "yesterday", "3 days ago", then the date.

const DAY_IN_MILLISECONDS = 86_400_000;
/** From this many days on, the date says more than how long ago it was. */
const DAYS_BEFORE_DATES = 7;

/** Midnight of the day `moment` is in, as this place counts days. */
function startOfDay(moment: number): number {
  const day = new Date(moment);
  return new Date(day.getFullYear(), day.getMonth(), day.getDate()).getTime();
}

/** `savedAt` in words, seen from `now` (milliseconds); empty when it is not known. */
export function savedWhen(savedAt: number, now: number, language?: string): string {
  if (savedAt <= 0) {
    return "";
  }
  const days = Math.max(0, Math.round((startOfDay(now) - startOfDay(savedAt)) / DAY_IN_MILLISECONDS));
  const words =
    days < DAYS_BEFORE_DATES
      ? new Intl.RelativeTimeFormat(language, { numeric: "auto" }).format(-days, "day")
      : new Intl.DateTimeFormat(language, { dateStyle: "medium" }).format(new Date(savedAt));
  return words.charAt(0).toLocaleUpperCase(language) + words.slice(1);
}
