package org.kadr.mobile

import android.app.Activity
import android.view.WindowManager
import android.webkit.JavascriptInterface

/**
 * Keeps the phone's screen on while the page needs it, which asks for it as
 * `window.KadrScreen` (`state/screenOn.svelte.ts`): while it plays, exports,
 * analyses, copies files or measures. Android's web view has no Screen Wake
 * Lock API, and a screen turning off would stop the page's animation frames.
 * The rest of the time the phone turns its screen off as usual.
 */
class PhoneScreen(private val activity: Activity) {
  /** The page calls from a thread of its own: windows belong to the main one. */
  @JavascriptInterface
  fun keepOn(isKeptOn: Boolean) {
    activity.runOnUiThread {
      if (isKeptOn) {
        activity.window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
      } else {
        activity.window.clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
      }
    }
  }

  companion object {
    /** The name the page finds this object by. */
    const val PAGE_NAME = "KadrScreen"
  }
}
