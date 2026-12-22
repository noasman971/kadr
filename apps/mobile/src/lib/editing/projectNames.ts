// What a project can be called (decision record 0144): the back end's rule
// (`app_folders.rs`, `is_project_name`), told while the name is typed.

/** The most letters the name's field takes; with two- to four-byte letters the back end's limit in bytes may come first. */
export const LONGEST_PROJECT_NAME = 100;
/** The back end's limit: a file name takes 255 bytes, and exports add to the project's. */
const LONGEST_PROJECT_NAME_IN_BYTES = 200;
/** What no file name may hold on Android's shared storage or on Windows, control characters included. */
const REFUSED_LETTERS = /[/\\:*?"<>|\p{Cc}]/u;

/** Whether a project can be called `name`, once the spaces around it are gone. */
export function isProjectName(name: string): boolean {
  const trimmed = name.trim();
  return (
    trimmed !== "" &&
    !trimmed.startsWith(".") &&
    !trimmed.endsWith(".") &&
    !REFUSED_LETTERS.test(trimmed) &&
    new TextEncoder().encode(trimmed).length <= LONGEST_PROJECT_NAME_IN_BYTES
  );
}
