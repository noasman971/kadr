import { beforeEach, describe, expect, it, vi } from "vitest";

import type { ProjectView, SaveOutcome } from "../api/types";

const backend = vi.hoisted(() => ({
  waitUntilSaved: vi.fn<() => Promise<SaveOutcome | null>>(),
  getProjectView: vi.fn<() => Promise<ProjectView | null>>(),
}));
vi.mock("../api/backend", () => ({ backend }));

const { editor } = await import("./editor.svelte");
const { saveState, SLOW_SAVE_IN_MILLISECONDS } = await import("./saveState.svelte");

function viewAt(revision: number, saveFailure: string | null = null, openingIdentity = 1): ProjectView {
  return { openingIdentity, revision, saveFailure, settings: {}, durationTicks: 0, media: [], tracks: [] } as unknown as ProjectView;
}

/** Holds back the back end's answers, given one by one. */
function heldAnswers(): Array<(outcome: SaveOutcome | null) => void> {
  const answers: Array<(outcome: SaveOutcome | null) => void> = [];
  backend.waitUntilSaved.mockImplementation(() => new Promise((resolve) => answers.push(resolve)));
  return answers;
}

const settled = (): Promise<void> => new Promise((resolve) => setTimeout(resolve));

describe("whether the project is saved", () => {
  beforeEach(async () => {
    backend.waitUntilSaved.mockReset().mockResolvedValue(null);
    editor.showProject(viewAt(1));
    await settled();
  });

  it("says a change was not saved without waiting for the next one", async () => {
    const answers = heldAnswers();
    editor.acceptView(viewAt(2));
    expect(saveState.failure).toBeNull();
    answers[0]!({ openingIdentity: 1, saveFailure: "the disk is full", missingFilesChanged: false });
    await settled();
    expect(saveState.failure).toBe("the disk is full");

    // The next change is saved: the view still knew about the failure only.
    editor.acceptView(viewAt(3, "the disk is full"));
    answers[1]!({ openingIdentity: 1, saveFailure: null, missingFilesChanged: false });
    await settled();
    expect(saveState.failure).toBeNull();
  });

  it("says that a slow save is still going on, and only then", async () => {
    vi.useFakeTimers();
    try {
      const answers = heldAnswers();
      editor.acceptView(viewAt(2));
      await vi.advanceTimersByTimeAsync(SLOW_SAVE_IN_MILLISECONDS - 1);
      expect(saveState.isSlow).toBe(false);
      await vi.advanceTimersByTimeAsync(1);
      expect(saveState.isSlow).toBe(true);
      answers[0]!({ openingIdentity: 1, saveFailure: null, missingFilesChanged: false });
      await vi.advanceTimersByTimeAsync(0);
      expect(saveState.isSlow).toBe(false);

      // An ordinary save says nothing, even long after.
      editor.acceptView(viewAt(3));
      answers[1]!({ openingIdentity: 1, saveFailure: null, missingFilesChanged: false });
      await vi.advanceTimersByTimeAsync(2 * SLOW_SAVE_IN_MILLISECONDS);
      expect(saveState.isSlow).toBe(false);
    } finally {
      vi.useRealTimers();
    }
  });

  it("waits once for the changes made while it was waiting", async () => {
    const answers = heldAnswers();
    editor.acceptView(viewAt(2));
    editor.acceptView(viewAt(3));
    editor.acceptView(viewAt(4));
    expect(answers).toHaveLength(1);
    answers[0]!({ openingIdentity: 1, saveFailure: null, missingFilesChanged: false });
    await settled();
    expect(answers).toHaveLength(2);
    answers[1]!({ openingIdentity: 1, saveFailure: "gone", missingFilesChanged: false });
    await settled();
    expect(answers).toHaveLength(2);
    expect(saveState.failure).toBe("gone");
  });

  it("leaves out the end of a save of the project left", async () => {
    const answers = heldAnswers();
    editor.acceptView(viewAt(2));
    editor.showProject(viewAt(1, null, 2));
    answers[0]!({ openingIdentity: 1, saveFailure: "the disk is full", missingFilesChanged: false });
    await settled();
    expect(saveState.failure).toBeNull();
    answers[1]!({ openingIdentity: 2, saveFailure: null, missingFilesChanged: false });
    await settled();
    expect(saveState.failure).toBeNull();
  });

  it("asks for the view again when a file was lost or found, and only then", async () => {
    const answers = heldAnswers();
    const lost = { ...viewAt(2), name: "with a file missing" };
    backend.getProjectView.mockReset().mockResolvedValue(lost);
    editor.acceptView(viewAt(2));
    answers[0]!({ openingIdentity: 1, saveFailure: null, missingFilesChanged: true });
    await settled();
    expect(editor.view?.name).toBe("with a file missing");
    expect(answers).toHaveLength(2);
    answers[1]!({ openingIdentity: 1, saveFailure: null, missingFilesChanged: false });
    await settled();
    expect(backend.getProjectView).toHaveBeenCalledTimes(1);
  });

  it("does not ask for the view of the project left", async () => {
    const answers = heldAnswers();
    backend.getProjectView.mockReset().mockResolvedValue(null);
    editor.acceptView(viewAt(2));
    editor.showProject(viewAt(1, null, 2));
    answers[0]!({ openingIdentity: 1, saveFailure: null, missingFilesChanged: true });
    await settled();
    expect(backend.getProjectView).not.toHaveBeenCalled();
    answers[1]!({ openingIdentity: 2, saveFailure: null, missingFilesChanged: false });
    await settled();
  });

  it("keeps what the view says when the back end does not answer", async () => {
    backend.waitUntilSaved.mockRejectedValue(new Error("no answer"));
    editor.acceptView(viewAt(2, "the disk is full"));
    await settled();
    expect(saveState.failure).toBe("the disk is full");
    // And goes on following.
    backend.waitUntilSaved.mockResolvedValue({ openingIdentity: 1, saveFailure: null, missingFilesChanged: false });
    editor.acceptView(viewAt(3, "the disk is full"));
    await settled();
    expect(saveState.failure).toBeNull();
  });
});
