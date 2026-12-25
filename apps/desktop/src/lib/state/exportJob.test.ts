import { beforeEach, expect, it, vi } from "vitest";

import type { ExportEvent, ExportSettings, ProjectSoundCredits, ProjectView } from "../api/types";

const backend = vi.hoisted(() => ({
  startExport: vi.fn<(settings: ExportSettings, onEvent: (event: ExportEvent) => void) => Promise<unknown>>(),
  projectSoundCredits: vi.fn<(openingIdentity: number) => Promise<ProjectSoundCredits>>(),
}));
const toasts = vi.hoisted(() => ({ show: vi.fn() }));

vi.mock("../api/backend", () => ({ backend }));
vi.mock("./toasts.svelte", () => ({ toasts }));
vi.mock("@tauri-apps/plugin-dialog", () => ({ ask: vi.fn() }));

const { editor } = await import("./editor.svelte");
const { exportJob } = await import("./exportJob.svelte");

const settled = () => new Promise((resolve) => setTimeout(resolve, 0));
const settingsFor = (format: ExportSettings["format"]) =>
  ({ filePath: "C:/Videos/Lisbon.mp4", format, replacesExistingFile: false }) as ExportSettings;
const FINISHED = { type: "finished", filePath: "C:/Videos/Lisbon.mp4", warnings: [] } as unknown as ExportEvent;

let send: (event: ExportEvent) => void = () => undefined;

beforeEach(() => {
  vi.clearAllMocks();
  backend.startExport.mockImplementation((_, onEvent) => {
    send = onEvent;
    return Promise.resolve();
  });
  editor.showProject({ openingIdentity: 4, revision: 0, durationTicks: 1000, media: [], tracks: [] } as unknown as ProjectView);
});

it("keeps the credits of the file exported, not of the project edited since", async () => {
  backend.projectSoundCredits.mockResolvedValue({ text: "Epic Unease, by Kevin MacLeod", soundCount: 1 });
  exportJob.openDialog();
  await exportJob.start(settingsFor("mp4"));
  await settled();
  // The music is replaced while the export goes on.
  backend.projectSoundCredits.mockResolvedValue({ text: null, soundCount: 0 });
  send(FINISHED);
  await settled();
  expect(exportJob.creditsText).toBe("Epic Unease, by Kevin MacLeod");
  exportJob.closeDialog();
});

it("says that an author is to name when the window was folded away", async () => {
  backend.projectSoundCredits.mockResolvedValue({ text: "Epic Unease, by Kevin MacLeod", soundCount: 1 });
  exportJob.keepEditing();
  await exportJob.start(settingsFor("mp4"));
  await settled();
  send(FINISHED);
  const withCredit: string = toasts.show.mock.calls[0]?.[0].message;

  // Pictures play nothing.
  await exportJob.start(settingsFor("gif"));
  await settled();
  send(FINISHED);
  const without: string = toasts.show.mock.calls[1]?.[0].message;
  expect(exportJob.creditsText).toBeNull();
  expect(withCredit.startsWith(without)).toBe(true);
  expect(withCredit.length).toBeGreaterThan(without.length);
});
