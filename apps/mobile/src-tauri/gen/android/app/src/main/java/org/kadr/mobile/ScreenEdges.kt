package org.kadr.mobile

import android.app.Activity
import android.view.View
import android.webkit.JavascriptInterface
import android.webkit.WebView
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat
import kotlin.math.ceil

/**
 * Says how much of the page the system covers: the status bar, the navigation
 * bar and the keyboard. The page asks for it as `window.KadrScreenEdges`
 * (`state/screenEdges.ts`) and is told when it changes. Android's web view
 * gives a page its bars and its keyboard only since versions 136 and 139; an
 * older one draws the page under the clock and the keyboard over its sheets.
 */
class ScreenEdges(activity: Activity, private val webView: WebView) {
  /**
   * What holds the web view, and fills the screen as it does. Not the web view:
   * a view has one listener, and ours would take the place of any the web view
   * set itself.
   */
  private val content: View = activity.findViewById(android.R.id.content)

  /** Status bar, navigation bar and keyboard, in CSS pixels. */
  @Volatile
  private var heights = "0 0 0"

  /** The page calls from a thread of its own. */
  @JavascriptInterface
  fun heights(): String = heights

  /** Follows the system's bars and keyboard. The web view still gets them too. */
  fun follow() {
    ViewCompat.setOnApplyWindowInsetsListener(content) { view, insets ->
      tellPage(insets)
      ViewCompat.onApplyWindowInsets(view, insets)
    }
    askAgain()
  }

  /**
   * Has the system give them again: the display's size may change (a rotation, a
   * phone unfolded) or how many of its pixels make one of the page's, which
   * changes the heights while the bars stay the same.
   */
  fun askAgain() {
    ViewCompat.requestApplyInsets(content)
  }

  private fun tellPage(insets: WindowInsetsCompat) {
    val bars = insets.getInsets(
      WindowInsetsCompat.Type.systemBars() or WindowInsetsCompat.Type.displayCutout(),
    )
    val keyboard = insets.getInsets(WindowInsetsCompat.Type.ime())
    val density = content.resources.displayMetrics.density
    val newHeights = listOf(bars.top, bars.bottom, keyboard.bottom)
      .joinToString(" ") { height -> ceil(height / density).toInt().toString() }
    // The system gives them again for many reasons: the page measures only when
    // something moved.
    if (newHeights != heights) {
      heights = newHeights
      webView.evaluateJavascript("window.kadrScreenEdgesChanged?.()", null)
    }
  }

  companion object {
    /** The name the page finds this object by. */
    const val PAGE_NAME = "KadrScreenEdges"
  }
}
