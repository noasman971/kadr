// The phone's short vibrations (decision record 0147): a light one when what a
// finger moves snaps into place, a firmer one when a long press takes hold.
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

/** Something snapped into place, or passed a step. */
export function hapticTick(): void {
  phoneHaptics()?.tick();
}

/** A long press took hold of something. */
export function hapticGrab(): void {
  phoneHaptics()?.grab();
}
