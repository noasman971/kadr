// The mobile format tool (phase 9p, decision record 0152), with a stand-in
// editor: what each choice sends, and for which project.

import { describe, expect, it } from "vitest";

import type { EditRequest, ProjectView } from "$desktop/api/types";

import { FormatTool } from "./formatTool.svelte";

function projectView(openingIdentity = 7, width = 1080, height = 1920): ProjectView {
  return {
    openingIdentity,
    revision: 1,
    adoptsFirstVideoFormat: false,
    durationTicks: 0,
    settings: {
      canvasWidth: width,
      canvasHeight: height,
      frameRateNumerator: 30,
      frameRateDenominator: 1,
      audioSampleRate: 48_000,
      backgroundColor: "#000000FF",
    },
    tracks: [],
  } as unknown as ProjectView;
}

function standInEditor() {
  const editor = {
    view: projectView() as ProjectView | null,
    sent: [] as Array<{ request: EditRequest; openingIdentity: number | null }>,
    paused: false,
    pause() {
      editor.paused = true;
    },
    async edit(request: EditRequest, openingIdentity: number | null) {
      editor.sent.push({ request, openingIdentity });
      return [];
    },
  };
  return editor;
}

describe("the format tool", () => {
  it("shows the project's shape, frame rate and background", () => {
    const editor = standInEditor();
    const tool = new FormatTool(editor);
    expect(tool.view).toBeNull();
    tool.open();
    expect(editor.paused).toBe(true);
    expect(tool.shape).toBe("vertical");
    expect(tool.frameRate).toBe("30");
    expect(tool.backgroundColor).toBe("#000000");
    editor.view = projectView(7, 1000, 1000 + 2);
    expect(tool.shape).toBeNull();
  });

  it("keeps the shorter side for a new shape, and sends nothing for the same one", () => {
    const editor = standInEditor();
    const tool = new FormatTool(editor);
    tool.open();
    tool.chooseShape("vertical");
    tool.chooseShape("landscape");
    tool.chooseShape("portrait");
    expect(editor.sent).toEqual([
      { request: { type: "setCanvasSize", width: 1920, height: 1080 }, openingIdentity: 7 },
      { request: { type: "setCanvasSize", width: 1080, height: 1350 }, openingIdentity: 7 },
    ]);
  });

  it("sends the frame rate and the background colour alone", () => {
    const editor = standInEditor();
    const tool = new FormatTool(editor);
    tool.open();
    tool.chooseFrameRate("30");
    tool.chooseFrameRate("25");
    tool.chooseBackground("#000000");
    tool.chooseBackground("#ffffff");
    expect(editor.sent.map((sent) => sent.request)).toEqual([
      { type: "setProjectSettings", changes: { frameRate: "25" } },
      { type: "setProjectSettings", changes: { backgroundColor: "#ffffff" } },
    ]);
  });

  it("sends nothing once another project is shown", () => {
    const editor = standInEditor();
    const tool = new FormatTool(editor);
    tool.open();
    editor.view = projectView(8);
    tool.chooseShape("square");
    tool.chooseFrameRate("60");
    expect(editor.sent).toEqual([]);
    expect(tool.view).toBeNull();
    tool.forget();
    expect(tool.isOpen).toBe(false);
  });
});
