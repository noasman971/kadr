// The phone's short vibrations (decision record 0147): a light one when what a
// finger moves lands somewhere (a guide, a cut, a slider's step), a firmer one
// when a long press takes hold.
// Android's side (`HapticFeedback.kt`) asks the system for its own effects, so
// a phone set to give no touch feedback stays still; on a computer nothing
// happens.

/** What `MainActivity.kt` gives the page. */
export interface PhoneHaptics {
  tick(): void;
  grab(): void;
}

declare global {
  interface Window {
    KadrHaptics?: PhoneHaptics;
  }
}

function phoneHaptics(): PhoneHaptics | undefined {
  return typeof window === "undefined" ? undefined : window.KadrHaptics;
}

/**
 * Something landed in place, or a slider passed a step. One whose steps are too
 * close to be told apart ticks only at the value that changes nothing
 * (`isFelt`, `sliderGesture.ts`).
 */
export function hapticTick(): void {
  phoneHaptics()?.tick();
}

/** A long press took hold of something. */
export function hapticGrab(): void {
  phoneHaptics()?.grab();
}
