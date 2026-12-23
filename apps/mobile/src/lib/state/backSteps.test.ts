import { describe, expect, it, vi } from "vitest";

import { addBackStep, goBackOneStep } from "./backSteps";

describe("the phone's back button", () => {
  it("leaves the last thing opened first, then the app", () => {
    const closeProject = vi.fn();
    const closeSheet = vi.fn();
    const projectClosed = addBackStep(closeProject);
    const sheetClosed = addBackStep(closeSheet);
    expect(goBackOneStep()).toBe(true);
    expect(closeSheet).toHaveBeenCalledOnce();
    expect(closeProject).not.toHaveBeenCalled();
    sheetClosed();
    expect(goBackOneStep()).toBe(true);
    expect(closeProject).toHaveBeenCalledOnce();
    projectClosed();
    expect(goBackOneStep()).toBe(false);
  });

  it("forgets a step taken away out of order", () => {
    const first = vi.fn();
    const second = vi.fn();
    const removeFirst = addBackStep(first);
    const removeSecond = addBackStep(second);
    removeFirst();
    goBackOneStep();
    expect(second).toHaveBeenCalledOnce();
    expect(first).not.toHaveBeenCalled();
    removeSecond();
    expect(goBackOneStep()).toBe(false);
  });

  it("leaves what is on top on the screen, whatever the order the steps came in", () => {
    const left: string[] = [];
    const remove = (["sheet", "selection", "panel", "project", "fullScreen"] as const).map((level) => {
      const takeAway = addBackStep(() => {
        left.push(level);
        takeAway();
      }, level);
      return takeAway;
    });
    while (goBackOneStep());
    expect(left).toEqual(["sheet", "panel", "fullScreen", "selection", "project"]);
    remove.forEach((takeAway) => takeAway());
  });

  it("keeps a sheet over the selection that changes under it", () => {
    const closeSheet = vi.fn();
    const deselect = vi.fn();
    const sheetClosed = addBackStep(closeSheet, "sheet");
    const selectionGone = addBackStep(deselect, "selection");
    goBackOneStep();
    expect(closeSheet).toHaveBeenCalledOnce();
    expect(deselect).not.toHaveBeenCalled();
    sheetClosed();
    selectionGone();
  });
});
