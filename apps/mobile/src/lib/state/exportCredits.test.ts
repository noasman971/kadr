// The credits an exported file owes: asked for what plays, and never an older answer.

import { afterEach, beforeEach, expect, it, vi } from "vitest";

import type { ProjectSoundCredits } from "$desktop/api/types";

const backend = vi.hoisted(() => ({
  projectSoundCredits: vi.fn<(openingIdentity: number) => Promise<ProjectSoundCredits>>(),
}));
vi.mock("../api/editorBackend", () => backend);

const { ExportCredits } = await import("./exportCredits.svelte");

beforeEach(() => void vi.clearAllMocks());
afterEach(() => vi.unstubAllGlobals());

/** The page's two ways of copying: whether each one works. */
function pageThatCopies(withCommand: boolean, withClipboard: boolean): void {
  const field = { style: {}, select: () => undefined, remove: () => undefined };
  vi.stubGlobal("document", {
    createElement: () => field,
    body: { append: () => undefined },
    execCommand: () => withCommand,
  });
  const writeText = () => (withClipboard ? Promise.resolve() : Promise.reject(new Error("refused")));
  vi.stubGlobal("navigator", { clipboard: { writeText } });
}

it("asks what a video or its sound owes, and nothing for what plays nothing", async () => {
  backend.projectSoundCredits.mockResolvedValue({ text: "Epic Unease, Kevin MacLeod", soundCount: 1 });
  const credits = new ExportCredits();
  for (const format of ["gif", "png", "jpeg"] as const) {
    await credits.ask(4, format);
  }
  await credits.ask(null, "mp4");
  expect(backend.projectSoundCredits).not.toHaveBeenCalled();
  for (const format of ["mp4", "mp3"] as const) {
    await credits.ask(4, format);
    expect(credits.text).toContain("Kevin MacLeod");
  }
  credits.forget();
  expect(credits.text).toBeNull();
});

it("never fails, and keeps the last export's credits", async () => {
  const credits = new ExportCredits();
  backend.projectSoundCredits.mockRejectedValueOnce({ code: "projectChanged", details: "", fileName: null });
  await credits.ask(4, "mp4");
  expect(credits.text).toBeNull();

  let answerFirst: (answer: ProjectSoundCredits) => void = () => undefined;
  backend.projectSoundCredits.mockImplementationOnce(() => new Promise((resolve) => (answerFirst = resolve)));
  backend.projectSoundCredits.mockResolvedValueOnce({ text: "by B", soundCount: 1 });
  const first = credits.ask(4, "mp4");
  await credits.ask(4, "mp4");
  answerFirst({ text: "by A", soundCount: 1 });
  await first;
  expect(credits.text).toBe("by B");
});

it("shows the text to copy by hand when the page can copy it in neither way", async () => {
  backend.projectSoundCredits.mockResolvedValue({ text: "Epic Unease, Kevin MacLeod", soundCount: 1 });
  const credits = new ExportCredits();
  await credits.ask(4, "mp4");
  pageThatCopies(false, false);
  await credits.copy();
  expect(credits).toMatchObject({ isToBeCopiedByHand: true, hasJustBeenCopied: false });

  // A page without the clipboard's own interface is no reason to fail.
  vi.stubGlobal("navigator", {});
  await credits.copy();
  expect(credits.isToBeCopiedByHand).toBe(true);

  for (const [withCommand, withClipboard] of [[true, false], [false, true]] as const) {
    pageThatCopies(withCommand, withClipboard);
    await credits.copy();
    expect(credits).toMatchObject({ isToBeCopiedByHand: false, hasJustBeenCopied: true });
  }
  credits.forget();
  expect(credits).toMatchObject({ isToBeCopiedByHand: false, hasJustBeenCopied: false });
});
