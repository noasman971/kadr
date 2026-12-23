package org.kadr.mobile

import android.os.Build
import android.view.HapticFeedbackConstants
import android.view.View
import android.webkit.JavascriptInterface

/**
 * The phone's short vibrations (decision record 0147), which the page asks for
 * as `window.KadrHaptics` (`gestures/haptics.ts`): when what a finger moves
 * snaps into place, and when a long press takes hold of a clip.
 *
 * They are the system's own effects, asked for on the web view: no permission is
 * needed, and a phone set to give no touch feedback stays still.
 */
class HapticFeedback(private val view: View) {
  /** The lightest effect: something snapped into place, or a slider passed a step. */
  @JavascriptInterface
  fun tick() {
    perform(
      if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
        HapticFeedbackConstants.SEGMENT_TICK
      } else {
        HapticFeedbackConstants.CLOCK_TICK
      }
    )
  }

  /** A firmer effect: a long press took hold of something. */
  @JavascriptInterface
  fun grab() {
    perform(HapticFeedbackConstants.LONG_PRESS)
  }

  /** The page calls from a thread of its own: views belong to the main one. */
  private fun perform(effect: Int) {
    view.post { view.performHapticFeedback(effect) }
  }

  companion object {
    /** The name the page finds this object by. */
    const val PAGE_NAME = "KadrHaptics"
  }
}
