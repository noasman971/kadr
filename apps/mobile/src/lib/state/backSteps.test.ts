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
});
