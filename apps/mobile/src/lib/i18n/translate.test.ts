import { describe, expect, it } from "vitest";

import { mobileEnglishMessages } from "./messages.en";
import { mobileFrenchMessages } from "./messages.fr";
import { describeEditorFailure, translate, translateErrorCode, translateUndoLabel } from "./translate";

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

  it("say a file that could not be copied, whose name the phone does not give", () => {
    for (const code of ["mediaUnreadable", "lutUnreadable", "subtitlesUnreadable"]) {
      const sentence = describeEditorFailure({ code, details: "Unable to resolve host", fileName: null });
      expect(sentence, code).toBe(translate("editor.fileUnreadable"));
    }
    const look = describeEditorFailure({ code: "lutUnreadable", details: "no size", fileName: "Warm.cube" });
    expect(look).toContain("“Warm.cube”");
  });

  it("say that the phone is full rather than blame the file or the connection", () => {
    const sentence = describeEditorFailure({ code: "storageFull", details: "ENOSPC", fileName: null });
    expect(sentence).toBe(translateErrorCode("storageFull"));
    expect(sentence).not.toContain("ENOSPC");
  });

  it("speak to the user as \"vous\", and never leave a plural in brackets", () => {
    const familiar = /(^|[^\p{L}])(tu|te|toi|ton|ta|tes|[\p{L}]+-(?:toi|en|le|la|les))(?=[^\p{L}]|$)/iu;
    for (const [key, words] of Object.entries(mobileFrenchMessages)) {
      const found = familiar.exec(words)?.[2];
      // "enregistrez-le" is polite, "enregistre-le" is not.
      expect(found === undefined || /ez-/.test(found), `${key}: ${words}`).toBe(true);
    }
    for (const words of [...Object.values(mobileFrenchMessages), ...Object.values(mobileEnglishMessages)]) {
      expect(words).not.toMatch(/\(\p{L}{1,2}\)/u);
    }
  });
});
