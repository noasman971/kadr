import { describe, expect, it } from "vitest";

import { describeEditorFailure, translate, translateUndoLabel } from "./translate";

describe("the mobile texts", () => {
  it("fill their placeholders", () => {
    expect(translate("editor.undone", { step: "x" })).toContain("x");
  });

  it("name undo steps and errors with the desktop's words", () => {
    expect(translateUndoLabel("rippleTrimClip")).not.toBe("rippleTrimClip");
    expect(translateUndoLabel("somethingNew")).toBe("somethingNew");
    const sentence = describeEditorFailure({ code: "mediaUnreadable", details: "no stream", fileName: "IMG_1.mp4" });
    expect(sentence).toContain("“IMG_1.mp4”");
    expect(sentence).not.toContain("{name}");
    expect(describeEditorFailure({ code: "notACode", details: "the engine's words" })).toBe("the engine's words");
    expect(describeEditorFailure(new Error("broken"))).toBe("broken");
  });
});
