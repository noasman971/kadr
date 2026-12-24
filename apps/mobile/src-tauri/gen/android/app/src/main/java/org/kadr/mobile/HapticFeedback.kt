package org.kadr.mobile

import android.content.Context
import android.media.AudioAttributes
import android.os.Build
import android.os.VibrationAttributes
import android.os.VibrationEffect
import android.os.Vibrator
import android.os.VibratorManager
import android.webkit.JavascriptInterface

/**
 * The phone's short vibrations (decision records 0147 and 0148), which the page asks for
 * as `window.KadrHaptics` (`gestures/haptics.ts`): when a finger passes a step, when what
 * it moves lands in line with something, and when a long press takes hold of a clip.
 *
 * They are played on the vibrator itself: the lightest effects a view can ask for
 * (`performHapticFeedback`) are played by some phones too softly to be felt. They are
 * marked as touch feedback, so a phone set to give none stays still.
 */
class HapticFeedback(context: Context) {
  private val vibrator: Vibrator? = vibratorOf(context)?.takeIf { it.hasVibrator() }

  /** A light click: a slider or a cut passed. */
  @JavascriptInterface
  fun tick() = play(Strength.LIGHT)

  /** A firm click: what the finger moves landed in line with something, and holds there. */
  @JavascriptInterface
  fun land() = play(Strength.FIRM)

  /** A firm click: a long press took hold of something. */
  @JavascriptInterface
  fun grab() = play(Strength.FIRM)

  private enum class Strength { LIGHT, FIRM }

  private fun play(strength: Strength) {
    val vibrator = vibrator ?: return
    val effect = effectOf(strength)
    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
      vibrator.vibrate(effect, VibrationAttributes.createForUsage(VibrationAttributes.USAGE_TOUCH))
    } else {
      // Android reads this sound usage as touch feedback.
      val touch = AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_ASSISTANCE_SONIFICATION).build()
      @Suppress("DEPRECATION")
      vibrator.vibrate(effect, touch)
    }
  }

  private fun effectOf(strength: Strength): VibrationEffect =
    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
      VibrationEffect.createPredefined(
        when (strength) {
          Strength.LIGHT -> VibrationEffect.EFFECT_CLICK
          Strength.FIRM -> VibrationEffect.EFFECT_HEAVY_CLICK
        }
      )
    } else {
      val milliseconds = when (strength) {
        Strength.LIGHT -> 12L
        Strength.FIRM -> 25L
      }
      VibrationEffect.createOneShot(milliseconds, VibrationEffect.DEFAULT_AMPLITUDE)
    }

  companion object {
    /** The name the page finds this object by. */
    const val PAGE_NAME = "KadrHaptics"

    private fun vibratorOf(context: Context): Vibrator? =
      if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
        context.getSystemService(VibratorManager::class.java)?.defaultVibrator
      } else {
        @Suppress("DEPRECATION")
        context.getSystemService(Context.VIBRATOR_SERVICE) as? Vibrator
      }
  }
}
