// The sliders' finger (decision record 0147): a slide sideways or a tap
// changes the value, a scroll never does.

import { beforeEach, describe, expect, it, vi } from "vitest";

import { SliderGesture, isFelt, valueAt, type SliderScale } from "./sliderGesture";

/** From -5 to 5 over 200 pixels, 100 pixels from the screen's left. */
const SCALE: SliderScale = { left: 100, width: 200, minimum: -5, maximum: 5, step: 0.1 };

describe("the value under a finger", () => {
  it("is on a step, written without rounding errors", () => {
    expect(valueAt(100, SCALE)).toBe(-5);
    expect(valueAt(200, SCALE)).toBe(0);
    expect(valueAt(206, SCALE)).toBe(0.3);
    expect(valueAt(300, SCALE)).toBe(5);
  });

  it("stays between the lowest and the highest one", () => {
    expect(valueAt(-40, SCALE)).toBe(-5);
    expect(valueAt(900, SCALE)).toBe(5);
  });

  it("stops at the last step when the highest value is not on one", () => {
    expect(valueAt(300, { ...SCALE, minimum: 0, maximum: 1.05 })).toBe(1);
  });

  it("counts its steps from the lowest value", () => {
    expect(valueAt(200, { ...SCALE, minimum: 0.25, maximum: 1.25, step: 0.5 })).toBe(0.75);
  });

  it("is the lowest one on a slider with no room or no choice", () => {
    expect(valueAt(200, { ...SCALE, width: 0 })).toBe(-5);
    expect(valueAt(200, { ...SCALE, minimum: 0, maximum: 0 })).toBe(0);
  });
});

describe("what a finger feels", () => {
  it("is each step when they are far enough apart", () => {
    const durations = { ...SCALE, minimum: 0, maximum: 10, step: 1 };
    expect(isFelt(3, 4, durations, null)).toBe(true);
    expect(isFelt(4, 4, durations, null)).toBe(false);
  });

  it("is only the value that changes nothing when they are close", () => {
    expect(isFelt(0.4, 0.3, SCALE, 0)).toBe(false);
    expect(isFelt(0.1, 0, SCALE, 0)).toBe(true);
    expect(isFelt(0.2, -0.3, SCALE, 0)).toBe(true);
    expect(isFelt(0, 0.1, SCALE, 0)).toBe(false);
    expect(isFelt(0.1, 0, SCALE, null)).toBe(false);
  });
});

/** A slider standing on 1, and the input the browser moves by itself. */
class FakeSlider {
  value = 1;
  readonly finished: number[] = [];
  readonly input = {
    value: "1",
    disabled: false,
    setPointerCapture: vi.fn(),
    focus: vi.fn(),
  };
  readonly gesture = new SliderGesture({
    scaleOf: () => SCALE,
    shown: () => this.value,
    slide: (value) => (this.value = value),
    finish: (value) => void this.finished.push(value),
    putBack: (before) => (this.value = before),
  });

  touch(kind: "down" | "move" | "up" | "cancel", x: number, y: number, extra: Partial<PointerEvent> = {}): void {
    const event = {
      currentTarget: this.input,
      pointerId: 7,
      pointerType: "touch",
      button: 0,
      clientX: x,
      clientY: y,
      timeStamp: 1000,
      preventDefault: vi.fn(),
      ...extra,
    };
    this.gesture.handlers[`onpointer${kind}`](event as never);
  }

  /** The browser's input moved by itself to `value`. */
  inputs(value: number): void {
    this.input.value = String(value);
    this.gesture.handlers.oninput({ currentTarget: this.input } as never);
  }

  chooses(): void {
    this.gesture.handlers.onchange({ currentTarget: this.input } as never);
  }

  glassTouched(): void {
    this.gesture.handlers.ontouchstart();
  }

  glassLeft(): void {
    this.gesture.handlers.ontouchend({ targetTouches: [] } as never);
  }
}

describe("a finger on a slider", () => {
  let slider: FakeSlider;

  beforeEach(() => {
    slider = new FakeSlider();
  });

  it("slides once it moved more sideways than up", () => {
    slider.touch("down", 220, 50);
    slider.touch("move", 224, 51);
    expect(slider.value).toBe(1);
    slider.touch("move", 240, 58);
    expect(slider.value).toBe(2);
    // Sliding, it may go anywhere.
    slider.touch("move", 260, 160);
    slider.touch("up", 260, 160);
    expect(slider.finished).toEqual([3]);
  });

  it("taps where it went down", () => {
    slider.touch("down", 280, 50);
    expect(slider.value).toBe(1);
    slider.touch("up", 281, 52);
    expect(slider.finished).toEqual([4.1]);
  });

  it("changes nothing when it scrolls the sheet", () => {
    slider.touch("down", 280, 50);
    slider.touch("move", 281, 40);
    slider.touch("move", 240, 30);
    slider.touch("up", 200, 30);
    expect(slider.value).toBe(1);
    expect(slider.finished).toEqual([]);
  });

  it("changes nothing when it only stops a sheet that was scrolling", () => {
    slider.gesture.scrolled(960);
    slider.touch("down", 280, 50);
    slider.touch("up", 280, 50);
    expect(slider.finished).toEqual([]);
    slider.touch("down", 280, 50, { timeStamp: 1500 });
    slider.touch("up", 280, 50, { timeStamp: 1550 });
    expect(slider.finished).toEqual([4]);
  });

  it("puts the value back when the system takes it", () => {
    slider.touch("down", 220, 50);
    slider.touch("move", 280, 50);
    expect(slider.value).toBe(4);
    slider.touch("cancel", 280, 50);
    expect(slider.value).toBe(1);
    expect(slider.finished).toEqual([]);
  });

  it("is the only one: a second finger does nothing", () => {
    slider.touch("down", 220, 50);
    slider.touch("down", 290, 50, { pointerId: 8 });
    slider.touch("up", 290, 50, { pointerId: 8 });
    expect(slider.finished).toEqual([]);
    slider.touch("up", 220, 50);
    expect(slider.finished).toEqual([1]);
  });

  it("does nothing on a slider with nothing to choose", () => {
    slider.input.disabled = true;
    slider.touch("down", 280, 50);
    slider.touch("up", 280, 50);
    expect(slider.finished).toEqual([]);
  });
});

describe("the browser's own input", () => {
  let slider: FakeSlider;

  beforeEach(() => {
    slider = new FakeSlider();
  });

  it("is put back when it follows a finger that scrolls, even once the finger is gone", () => {
    slider.touch("down", 280, 50);
    slider.glassTouched();
    slider.inputs(4);
    expect(slider.input.value).toBe("1");
    slider.touch("cancel", 280, 20);
    slider.inputs(3.5);
    expect(slider.input.value).toBe("1");
    slider.glassLeft();
    slider.chooses();
    expect(slider.value).toBe(1);
    expect(slider.finished).toEqual([]);
  });

  it("does not send a tap's value twice", () => {
    slider.touch("down", 280, 50);
    slider.glassTouched();
    slider.touch("up", 280, 50);
    slider.glassLeft();
    slider.chooses();
    expect(slider.finished).toEqual([4]);
  });

  it("still takes a key's or a screen reader's value", () => {
    slider.inputs(1.1);
    expect(slider.value).toBe(1.1);
    slider.chooses();
    expect(slider.finished).toEqual([1.1]);
  });

  it("slides at once with a mouse, and takes the keys then", () => {
    slider.touch("down", 280, 50, { pointerType: "mouse" });
    expect(slider.value).toBe(4);
    expect(slider.input.focus).toHaveBeenCalled();
    expect(slider.input.setPointerCapture).toHaveBeenCalledWith(7);
  });
});
