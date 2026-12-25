// The credits an exported file owes: asked for what plays, and never an older answer.

import { beforeEach, expect, it, vi } from "vitest";

import type { ProjectSoundCredits } from "$desktop/api/types";

const backend = vi.hoisted(() => ({
  projectSoundCredits: vi.fn<(openingIdentity: number) => Promise<ProjectSoundCredits>>(),
}));
vi.mock("../api/editorBackend", () => backend);

const { ExportCredits } = await import("./exportCredits.svelte");

beforeEach(() => void vi.clearAllMocks());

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
