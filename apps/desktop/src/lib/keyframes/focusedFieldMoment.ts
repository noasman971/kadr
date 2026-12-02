// When a value typed into an animated setting's field is keyed (docs/ux.md,
// "Animate a clip"). Tested in focusedFieldMoment.test.ts.

/**
 * The moment an animated field's value is for: the playhead when the field took
 * the focus, while it has it. A click on the keyframe lane or the ruler moves the
 * playhead on `pointerdown`, and only then does the field lose the focus and send
 * what was typed: keyed at the playhead of that moment, the value would land at
 * the clicked time, or be refused there. Without the focus (a drag on the field's
 * label), the value is for the playhead.
 */
export class FocusedFieldMoment {
  private readonly currentPlayheadTicks: () => number;
  private playheadAtFocus: number | undefined = undefined;

  constructor(currentPlayheadTicks: () => number) {
    this.currentPlayheadTicks = currentPlayheadTicks;
  }

  /** The field took the focus. */
  noteFocus(): void {
    this.playheadAtFocus = this.currentPlayheadTicks();
  }

  /** The field lost the focus, after sending what was typed (`blur` comes before `focusout`). */
  noteFocusLost(): void {
    this.playheadAtFocus = undefined;
  }

  /** Where a value sent now is keyed, in timeline ticks. */
  timeTicks(): number {
    return this.playheadAtFocus ?? this.currentPlayheadTicks();
  }
}
