// What a finger, a key and a screen reader do to a slider (decision record
// 0147). The browser's own range input takes the finger's place the moment it
// goes down, before it can know that the finger only came to scroll the sheet:
// a swipe started on a slider changed the project. Here a finger slides once it
// moved more sideways than up or down, or taps; a finger that only stops a
// scroll does nothing, and what the input does by itself under one is undone.
// Keys and screen readers still go through the input.

/** How far a finger moves (CSS pixels) before it slides or scrolls rather than taps. */
const SLIDE_START_IN_CSS_PIXELS = 6;
/** A finger that comes this soon (milliseconds) after something scrolled stops it: it did not aim at the slider. */
const STILL_SCROLLING_IN_MILLISECONDS = 120;
/** Steps at least this far apart (CSS pixels) are felt one by one: closer ones would only buzz. */
const FELT_STEP_IN_CSS_PIXELS = 16;

/** A slider's values and where they are on the screen: the lowest at `left`, the highest `width` CSS pixels further. */
export interface SliderScale {
  left: number;
  width: number;
  minimum: number;
  maximum: number;
  step: number;
}

/** The slider a gesture acts on. */
export interface SliderTarget {
  scaleOf(input: HTMLInputElement): SliderScale;
  /** The value it shows now. */
  shown(): number;
  /** The finger, or a key, is on `value`, on a slider now at `scale`. */
  slide(value: number, scale: SliderScale): void;
  /** The finger left on `value`, or a key chose it. */
  finish(value: number): void;
  /** A scroll or the system took the finger: the slider stands on `before` again, as if never touched. */
  putBack(before: number): void;
}

type SliderEvent<Kind extends Event> = Kind & { currentTarget: EventTarget & HTMLInputElement };

interface Finger {
  pointerId: number;
  startX: number;
  startY: number;
  valueAtStart: number;
  isSliding: boolean;
  /** It came down on a moving sheet, to stop it: its tap is not one. */
  stopsScroll: boolean;
}

/** The value of `scale` closest to `x`, on one of its steps. */
export function valueAt(x: number, { left, width, minimum, maximum, step }: SliderScale): number {
  if (width <= 0 || maximum <= minimum) {
    return minimum;
  }
  const stepCount = (maximum - minimum) / step;
  // The highest value may not be on a step: the last one before it is then the end.
  const lastStep = Math.floor(stepCount + 1e-9);
  const nearest = Math.min(Math.max(Math.round(((x - left) / width) * stepCount), 0), lastStep);
  return Number((minimum + nearest * step).toFixed(Math.max(decimalsOf(step), decimalsOf(minimum))));
}

function decimalsOf(number: number): number {
  return (String(number).split(".")[1] ?? "").length;
}

/**
 * Whether a slider going from `before` to `after` is felt: at each of its steps
 * when a finger can tell them apart, otherwise where it reaches or goes through
 * `neutral`, the value that changes nothing (`null`: it has none on its way).
 */
export function isFelt(before: number, after: number, scale: SliderScale, neutral: number | null): boolean {
  if (before === after) {
    return false;
  }
  if ((scale.width * scale.step) / (scale.maximum - scale.minimum) >= FELT_STEP_IN_CSS_PIXELS) {
    return true;
  }
  return neutral !== null && before !== neutral && (after === neutral || before > neutral !== after > neutral);
}

export class SliderGesture {
  private finger: Finger | null = null;
  /** A finger is on the glass since it touched the input, even gone to scroll: the input still follows it by itself. */
  private isTouched = false;
  /** A key or a screen reader changed the input, and has not chosen the value yet. */
  private isKeyed = false;
  private scrolledAt = Number.NEGATIVE_INFINITY;

  constructor(private readonly target: SliderTarget) {}

  /** The input's event handlers, to spread on it. */
  readonly handlers = {
    onpointerdown: (event: SliderEvent<PointerEvent>): void => this.press(event),
    onpointermove: (event: SliderEvent<PointerEvent>): void => this.move(event),
    onpointerup: (event: SliderEvent<PointerEvent>): void => this.lift(event),
    onpointercancel: (event: SliderEvent<PointerEvent>): void => this.cancel(event),
    ontouchstart: (): void => void (this.isTouched = true),
    ontouchend: (event: SliderEvent<TouchEvent>): void => this.touchEnded(event),
    ontouchcancel: (event: SliderEvent<TouchEvent>): void => this.touchEnded(event),
    oninput: (event: SliderEvent<Event>): void => this.inputChanged(event.currentTarget),
    onchange: (event: SliderEvent<Event>): void => this.inputChosen(event.currentTarget),
  };

  /** Something scrolled at `timeStamp` (a scroll event's own). */
  scrolled(timeStamp: number): void {
    this.scrolledAt = timeStamp;
  }

  private press(event: SliderEvent<PointerEvent>): void {
    if (this.finger || event.button !== 0 || event.currentTarget.disabled) {
      return;
    }
    // No mouse events after it, which the input would follow too.
    event.preventDefault();
    const isMouse = event.pointerType === "mouse";
    this.finger = {
      pointerId: event.pointerId,
      startX: event.clientX,
      startY: event.clientY,
      valueAtStart: this.target.shown(),
      isSliding: isMouse,
      stopsScroll: event.timeStamp - this.scrolledAt < STILL_SCROLLING_IN_MILLISECONDS,
    };
    if (isMouse) {
      event.currentTarget.setPointerCapture(event.pointerId);
      event.currentTarget.focus();
      this.follow(event);
    }
  }

  private move(event: SliderEvent<PointerEvent>): void {
    const finger = this.finger;
    if (finger?.pointerId !== event.pointerId) {
      return;
    }
    if (!finger.isSliding) {
      const sideways = Math.abs(event.clientX - finger.startX);
      const upOrDown = Math.abs(event.clientY - finger.startY);
      if (Math.max(sideways, upOrDown) < SLIDE_START_IN_CSS_PIXELS) {
        return;
      }
      if (upOrDown >= sideways) {
        this.finger = null;
        return;
      }
      finger.isSliding = true;
    }
    this.follow(event);
  }

  private lift(event: SliderEvent<PointerEvent>): void {
    const finger = this.finger;
    if (finger?.pointerId === event.pointerId) {
      this.finger = null;
      if (finger.isSliding || !finger.stopsScroll) {
        this.target.finish(this.follow(event));
      }
    }
  }

  private cancel(event: SliderEvent<PointerEvent>): void {
    const finger = this.finger;
    if (finger?.pointerId === event.pointerId) {
      this.finger = null;
      if (finger.isSliding) {
        this.target.putBack(finger.valueAtStart);
      }
    }
  }

  private follow(event: SliderEvent<PointerEvent>): number {
    const scale = this.target.scaleOf(event.currentTarget);
    const value = valueAt(event.clientX, scale);
    this.target.slide(value, scale);
    return value;
  }

  private touchEnded(event: SliderEvent<TouchEvent>): void {
    this.isTouched = event.targetTouches.length > 0;
  }

  private inputChanged(input: HTMLInputElement): void {
    if (this.isTouched || this.finger) {
      input.value = String(this.target.shown());
      return;
    }
    this.isKeyed = true;
    this.target.slide(Number(input.value), this.target.scaleOf(input));
  }

  /** The input says it was left on a value: after a finger too, whose own value was sent already. */
  private inputChosen(input: HTMLInputElement): void {
    if (this.isKeyed) {
      this.isKeyed = false;
      this.target.finish(Number(input.value));
    } else {
      input.value = String(this.target.shown());
    }
  }
}
