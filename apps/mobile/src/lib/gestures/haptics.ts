// The phone's short vibrations (decision records 0147 and 0148): a light click
// when a finger passes a step or a cut, a firm one when what it moves lands in
// line with something and holds there, or when a long press takes hold.
// Android's side (`HapticFeedback.kt`) marks them as touch feedback, so a phone
// set to give none stays still; on a computer nothing happens.

/** What `MainActivity.kt` gives the page. */
export interface PhoneHaptics {
  tick(): void;
  land(): void;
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
 * A slider passed a step, the playhead a cut, a clip another place. A slider
 * whose steps are too close to be told apart ticks only at the value that
 * changes nothing (`isFelt`, `sliderGesture.ts`).
 */
export function hapticTick(): void {
  phoneHaptics()?.tick();
}

/** What a finger moves landed in line with something, and holds there. */
export function hapticLand(): void {
  phoneHaptics()?.land();
}

/** A long press took hold of something. */
export function hapticGrab(): void {
  phoneHaptics()?.grab();
}
