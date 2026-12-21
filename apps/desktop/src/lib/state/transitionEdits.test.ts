import { beforeEach, describe, expect, it, vi } from "vitest";

import type { EditRequest, EditResponse, ProjectView } from "../api/types";
import { TICKS_PER_SECOND } from "../time/ticks";

const backend = vi.hoisted(() => ({
  applyEdit: vi.fn<(request: EditRequest, openingIdentity: number | null) => Promise<EditResponse>>(),
}));
const toasts = vi.hoisted(() => ({ show: vi.fn() }));

vi.mock("../api/backend", () => ({ backend }));
vi.mock("./toasts.svelte", () => ({ toasts }));

const { editor } = await import("./editor.svelte");
const { ClipTransitionEdits } = await import("./transitionEdits");

/** The opening of the project the inspector was made on. */
const OPENING = 1;
/** Another project, opened by Claude since: its clip 5 is another clip. */
const OTHER_OPENING = 2;

/** A project whose track 2 holds clips 5 and 6. */
function projectView(openingIdentity: number): ProjectView {
  return {
    openingIdentity,
    revision: 1,
    name: `project ${openingIdentity}`,
    filePath: `C:/project ${openingIdentity}.kadr`,
    settings: { frameRateNumerator: 30, frameRateDenominator: 1 },
    tracks: [{ id: 2, clips: [{ id: 5, trackId: 2 }, { id: 6, trackId: 2 }] }],
  } as unknown as ProjectView;
}

describe("the transition edits of an inspector", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    editor.showProject(projectView(OPENING));
    backend.applyEdit.mockImplementation((_request, openingIdentity) =>
      Promise.resolve({
        view: projectView(openingIdentity ?? OPENING),
        outcome: { createdClipIds: [], notices: [] },
      }),
    );
  });

  it("go to the clip of the project the inspector was made on", async () => {
    const edits = new ClipTransitionEdits(editor, OPENING, 5);
    await edits.setDuration("start", 1.5);
    await edits.chooseKind("end", "slide");
    await edits.chooseKind("end", "none");
    await edits.applyToEveryCut("start", "track");
    await edits.removeAll("wholeTimeline");

    expect(backend.applyEdit.mock.calls).toEqual([
      [{ type: "setEdgeTransition", clipId: 5, edge: "start", changes: { durationTicks: 1.5 * TICKS_PER_SECOND } }, OPENING],
      [{ type: "setEdgeTransition", clipId: 5, edge: "end", changes: { kind: "slide" } }, OPENING],
      [{ type: "removeEdgeTransition", clipId: 5, edge: "end" }, OPENING],
      [
        {
          type: "applyTransitionToCuts",
          source: { type: "edge", clipId: 5, edge: "start" },
          scope: { type: "track", trackId: 2 },
        },
        OPENING,
      ],
      [{ type: "removeTransitions", scope: { type: "wholeTimeline" } }, OPENING],
    ]);
  });

  it("send nothing once Claude opened another project with a clip of the same id", async () => {
    // The inspector is made on clip 5, a duration is typed; Claude opens
    // another project, and the field sends its value as the inspector closes.
    const edits = new ClipTransitionEdits(editor, OPENING, 5);
    editor.showProject(projectView(OTHER_OPENING));

    await edits.setDuration("start", 1.5);
    await edits.set("start", { direction: "left" });
    await edits.chooseKind("start", "fade");
    await edits.chooseKind("start", "none");
    await edits.applyToEveryCut("start", "wholeTimeline");
    await edits.removeAll("track");

    expect(backend.applyEdit).not.toHaveBeenCalled();
    expect(toasts.show).not.toHaveBeenCalled();
  });

  it("send nothing once the clip is gone", async () => {
    const edits = new ClipTransitionEdits(editor, OPENING, 9);
    await edits.setDuration("end", 1);
    await edits.removeAll("wholeTimeline");
    expect(backend.applyEdit).not.toHaveBeenCalled();
  });
});
