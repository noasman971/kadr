import { beforeEach, describe, expect, it, vi } from "vitest";

import type { ClaudeChange, EditRequest, EditResponse, ProjectView } from "../api/types";

const backend = vi.hoisted(() => ({
  applyEdit: vi.fn<(request: EditRequest, openingIdentity: number | null) => Promise<EditResponse>>(),
  undo: vi.fn<(openingIdentity: number | null, revision: number | null) => Promise<ProjectView>>(),
}));
const toasts = vi.hoisted(() => ({ show: vi.fn() }));

vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn() }));
vi.mock("../api/backend", () => ({ backend }));
vi.mock("./toasts.svelte", () => ({ toasts }));

const { editor } = await import("./editor.svelte");
const { undoActionFor } = await import("./claude.svelte");

const OPENING = 3;
const MOVE_TITLE: EditRequest = { type: "setClipText", clipId: 2, changes: { alignment: "left" } };

function viewAt(revision: number, undoLabel: string | null): ProjectView {
  return {
    openingIdentity: OPENING,
    revision,
    name: "Interview",
    filePath: "C:/Interview.kadr",
    saveFailure: null,
    settings: { frameRateNumerator: 30, frameRateDenominator: 1 },
    adoptsFirstVideoFormat: false,
    durationTicks: 0,
    media: [],
    tracks: [],
    undoLabel,
    redoLabel: null,
  } as unknown as ProjectView;
}

/** Claude split clip 4: its step is on top at revision 5. */
function claudeSplit(): ClaudeChange {
  return {
    view: viewAt(5, "Claude: Split clip 4"),
    openedProject: false,
    stepLabel: "Split clip 4",
    changedClipIds: [4],
  };
}

function answer(view: ProjectView): EditResponse {
  return { view, outcome: { createdClipIds: [], notices: [] } };
}

/** Lets every promise callback already due run. */
async function settle(): Promise<void> {
  for (let turn = 0; turn < 10; turn += 1) {
    await Promise.resolve();
  }
}

describe("the Undo of Claude's notice", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    editor.showProject(claudeSplit().view);
  });

  it("undoes Claude's step, naming it to the back end, while it is the last one", async () => {
    const action = undoActionFor(claudeSplit());
    expect(action?.isAvailable?.()).toBe(true);

    backend.undo.mockResolvedValueOnce(viewAt(6, null));
    action?.run();
    await settle();
    expect(backend.undo).toHaveBeenCalledWith(OPENING, 5);
  });

  it("hides once the user made a step after Claude's", async () => {
    const action = undoActionFor(claudeSplit());
    backend.applyEdit.mockResolvedValueOnce(answer(viewAt(6, "changeText")));

    await editor.edit(MOVE_TITLE);
    expect(action?.isAvailable?.()).toBe(false);
  });

  it("asks for Claude's step only, even when the user's step is still on its way", async () => {
    const action = undoActionFor(claudeSplit());
    let answerEdit: (response: EditResponse) => void = () => undefined;
    backend.applyEdit.mockReturnValueOnce(new Promise((resolve) => (answerEdit = resolve)));
    backend.undo.mockRejectedValueOnce({ code: "undoStepNotLast", details: "the project changed", fileName: null });

    const editing = editor.edit(MOVE_TITLE);
    // The button still shows: the user's step is not answered yet.
    expect(action?.isAvailable?.()).toBe(true);
    action?.run();
    answerEdit(answer(viewAt(6, "changeText")));
    await editing;
    await settle();

    // The back end refuses: the step on top is the user's, which stays.
    expect(backend.undo).toHaveBeenCalledWith(OPENING, 5);
    expect(editor.view?.revision).toBe(6);
    expect(toasts.show).toHaveBeenCalledWith(expect.objectContaining({ tone: "error" }));
  });

  it("offers nothing for a change that is not an undoable step of Claude's", () => {
    expect(undoActionFor({ ...claudeSplit(), stepLabel: null })).toBeUndefined();
  });
});
