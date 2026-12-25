import { beforeEach, describe, expect, it, vi } from "vitest";

import type { CommandError, ProjectView, SaveOutcome } from "../api/types";

const backend = vi.hoisted(() => ({
  waitUntilSaved: vi.fn<() => Promise<SaveOutcome | null>>(() => Promise.resolve(null)),
  finishSaving: vi.fn<() => Promise<void>>(),
  closeProject: vi.fn<(leavesUnsaved: boolean) => Promise<void>>(),
  closeWindow: vi.fn<(leavesUnsaved: boolean) => Promise<void>>(),
  saveProjectAs: vi.fn<(filePath: string) => Promise<ProjectView>>(),
}));
const save = vi.hoisted(() => vi.fn<() => Promise<string | null>>());
const windowEvents = vi.hoisted(() => new Map<string, (event: { payload: unknown }) => void>());
vi.mock("../api/backend", () => ({ backend }));
vi.mock("@tauri-apps/plugin-dialog", () => ({ save }));
vi.mock("@tauri-apps/api/event", () => ({
  listen: (name: string, listener: (event: { payload: unknown }) => void) => {
    windowEvents.set(name, listener);
    return Promise.resolve(() => windowEvents.delete(name));
  },
}));

const { editor } = await import("./editor.svelte");
const { leaving } = await import("./leaving.svelte");

const NOT_SAVED: CommandError = { code: "projectFileNotSaved", details: "the disk is full", fileName: "Holiday.kadr" };

function viewAt(revision: number, openingIdentity = 1): ProjectView {
  return {
    openingIdentity,
    revision,
    name: "Holiday",
    saveFailure: null,
    settings: {},
    durationTicks: 0,
    media: [],
    tracks: [],
  } as unknown as ProjectView;
}

describe("leaving the project", () => {
  beforeEach(() => {
    backend.finishSaving.mockReset().mockResolvedValue();
    backend.closeProject.mockReset().mockResolvedValue();
    backend.closeWindow.mockReset().mockResolvedValue();
    backend.saveProjectAs.mockReset().mockResolvedValue(viewAt(2));
    save.mockReset();
    leaving.stay();
    editor.showProject(viewAt(1));
  });

  it("goes home once the project is saved, asking nothing", async () => {
    let saved: () => void = () => undefined;
    backend.finishSaving.mockReturnValue(new Promise((resolve) => (saved = resolve)));
    const isLeft = vi.fn();
    const stopListening = editor.onProjectLeft(isLeft);
    const goingHome = leaving.goHome();
    await vi.waitFor(() => expect(backend.finishSaving).toHaveBeenCalled());
    // A second click while the disk is slow.
    await leaving.goHome();
    expect(backend.finishSaving).toHaveBeenCalledTimes(1);
    expect(isLeft).not.toHaveBeenCalled();
    expect(editor.view).not.toBeNull();
    saved();
    await goingHome;
    expect(isLeft).toHaveBeenCalledTimes(1);
    expect(backend.closeProject).toHaveBeenCalledExactlyOnceWith(false);
    expect(editor.view).toBeNull();
    expect(leaving.question).toBeNull();
    stopListening();
  });

  it("stays in a project that cannot be saved, and asks", async () => {
    backend.finishSaving.mockRejectedValue(NOT_SAVED);
    const isLeft = vi.fn();
    const stopListening = editor.onProjectLeft(isLeft);
    await leaving.goHome();
    expect(leaving.question?.destination).toBe("home");
    expect(leaving.question?.failure.details).toBe("the disk is full");
    // Nothing was told that the project is left: an analysis goes on.
    expect(isLeft).not.toHaveBeenCalled();
    expect(backend.closeProject).not.toHaveBeenCalled();
    expect(editor.view).not.toBeNull();
    stopListening();

    await leaving.leaveWithoutSaving();
    expect(backend.closeProject).toHaveBeenCalledExactlyOnceWith(true);
    expect(leaving.question).toBeNull();
    expect(editor.view).toBeNull();
  });

  it("asks too when the back end refuses to close at the last moment", async () => {
    backend.closeProject.mockRejectedValue(NOT_SAVED);
    await leaving.goHome();
    expect(leaving.question?.destination).toBe("home");
    expect(editor.view).not.toBeNull();
  });

  it("saves the project elsewhere, then leaves", async () => {
    backend.finishSaving.mockRejectedValueOnce(NOT_SAVED);
    await leaving.goHome();

    // The file dialog was closed: the question is still there.
    save.mockResolvedValueOnce(null);
    await leaving.saveElsewhereAndLeave();
    expect(backend.saveProjectAs).not.toHaveBeenCalled();
    expect(leaving.question).not.toBeNull();

    // That folder does not work either.
    save.mockResolvedValue("E:/Holiday.kadr");
    backend.saveProjectAs.mockRejectedValueOnce({ ...NOT_SAVED, details: "no such folder" });
    await leaving.saveElsewhereAndLeave();
    expect(leaving.question?.failure.details).toBe("no such folder");
    expect(editor.view).not.toBeNull();

    await leaving.saveElsewhereAndLeave();
    expect(backend.saveProjectAs).toHaveBeenLastCalledWith("E:/Holiday.kadr");
    expect(backend.closeProject).toHaveBeenCalledExactlyOnceWith(false);
    expect(editor.view).toBeNull();
  });

  it("does not save another project than the one asked about", async () => {
    backend.finishSaving.mockRejectedValueOnce(NOT_SAVED);
    await leaving.goHome();
    save.mockImplementation(() => {
      // Claude opens another project while the file dialog is on screen.
      editor.showProject(viewAt(1, 2));
      return Promise.resolve("E:/Holiday.kadr");
    });
    await leaving.saveElsewhereAndLeave();
    expect(backend.saveProjectAs).not.toHaveBeenCalled();
    expect(leaving.question).toBeNull();
    expect(editor.view?.openingIdentity).toBe(2);
  });

  it("asks when the window was kept open, and closes it as answered", async () => {
    const stopListening = await leaving.listen();
    const refuse = (): void => windowEvents.get("window-close-refused")?.({ payload: NOT_SAVED });
    refuse();
    expect(leaving.question?.destination).toBe("closeWindow");
    leaving.stay();
    expect(leaving.question).toBeNull();
    expect(backend.closeWindow).not.toHaveBeenCalled();

    refuse();
    save.mockResolvedValue("E:/Holiday.kadr");
    await leaving.saveElsewhereAndLeave();
    expect(backend.closeWindow).toHaveBeenLastCalledWith(false);

    refuse();
    await leaving.leaveWithoutSaving();
    expect(backend.closeWindow).toHaveBeenLastCalledWith(true);
    expect(backend.closeProject).not.toHaveBeenCalled();
    stopListening();
    expect(windowEvents.size).toBe(0);
  });
});
