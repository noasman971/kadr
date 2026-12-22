// What a slider shows and sends (decision record 0147): never the project's
// old value between a lift and its answer, and never a correction lost.

import { beforeEach, describe, expect, it } from "vitest";

import { SliderValue, type SliderValueHost } from "./sliderValue.svelte";

/** A project whose edits are answered when the test says so, in order. */
class FakeProject implements SliderValueHost {
  value = 0;
  readonly sent: number[] = [];
  readonly heard: Array<number | null> = [];
  trial: number | null = null;
  refusesEdits = false;
  private waiting: Array<() => void> = [];

  tryOut(value: number): void {
    this.trial = value;
  }

  dropTrial(): void {
    this.trial = null;
  }

  send(value: number): void {
    this.sent.push(value);
    this.waiting.push(() => {
      this.value = this.refusesEdits ? this.value : value;
    });
  }

  editsAnswered(): Promise<void> {
    return new Promise((resolve) => this.waiting.push(resolve));
  }

  moved(value: number | null): void {
    this.heard.push(value);
  }

  /** Answers every edit asked so far. */
  async answer(): Promise<void> {
    const waiting = this.waiting;
    this.waiting = [];
    waiting.forEach((answered) => answered());
    await new Promise((resolve) => setTimeout(resolve));
  }
}

describe("a slider's value", () => {
  let project: FakeProject;
  let slider: SliderValue;

  beforeEach(() => {
    project = new FakeProject();
    slider = new SliderValue(project);
  });

  function drag(...values: number[]): void {
    values.forEach((value) => slider.slide(value));
    void slider.finish(values[values.length - 1] ?? 0);
  }

  it("follows the finger, tried out and not sent", () => {
    slider.slide(3);
    expect(slider.shown).toBe(3);
    expect(slider.isMoving).toBe(true);
    expect(project.trial).toBe(3);
    expect(project.sent).toEqual([]);
  });

  it("stays where the finger left it until the project has it", async () => {
    drag(1, 2);
    expect(project.sent).toEqual([2]);
    expect(project.value).toBe(0);
    expect(slider.shown).toBe(2);
    expect(project.heard).toEqual([1, 2]);
    await project.answer();
    expect(slider.shown).toBe(2);
    expect(project.heard).toEqual([1, 2, null]);
  });

  it("goes back to the project's value when the edit is refused", async () => {
    project.refusesEdits = true;
    drag(2);
    expect(slider.shown).toBe(2);
    await project.answer();
    expect(slider.shown).toBe(0);
  });

  it("sends a quick correction back to the old value, after the first answer", async () => {
    drag(1);
    drag(0);
    expect(slider.shown).toBe(0);
    expect(project.sent).toEqual([1]);
    await project.answer();
    // The project says 1 for a moment: the slider does not.
    expect(project.value).toBe(1);
    expect(slider.shown).toBe(0);
    expect(project.sent).toEqual([1, 0]);
    await project.answer();
    expect(project.value).toBe(0);
    expect(slider.shown).toBe(0);
  });

  it("only sends the last of several quick corrections", async () => {
    drag(1);
    drag(2);
    drag(3);
    await project.answer();
    await project.answer();
    expect(project.sent).toEqual([1, 3]);
    expect(project.value).toBe(3);
  });

  it("sends nothing when the finger comes back to where it started", () => {
    drag(1, 0);
    expect(project.sent).toEqual([]);
    expect(project.trial).toBeNull();
    expect(project.heard).toEqual([1, 0, null]);
  });

  it("puts everything back when the finger is taken away", () => {
    slider.slide(4);
    slider.putBack();
    expect(slider.shown).toBe(0);
    expect(project.trial).toBeNull();
    expect(project.heard).toEqual([4, null]);
  });

  it("does not say the finger is gone when it is back before the answer", async () => {
    drag(1);
    slider.slide(2);
    await project.answer();
    expect(project.heard).toEqual([1, 2]);
    expect(slider.shown).toBe(2);
  });

  it("sends nothing once the slider is gone", async () => {
    slider.slide(4);
    slider.forget();
    expect(project.sent).toEqual([]);
    expect(project.trial).toBeNull();
    drag(1);
    slider.forget();
    expect(project.heard.at(-1)).toBeNull();
    await project.answer();
    expect(project.heard.filter((value) => value === null)).toHaveLength(2);
  });
});
