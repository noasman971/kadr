package org.kadr.mobile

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
class ScreenEdges(private val webView: WebView) {
  /** Status bar, navigation bar and keyboard, in CSS pixels. */
  @Volatile
  private var heights = "0 0 0"

  /** The page calls from a thread of its own. */
  @JavascriptInterface
  fun heights(): String = heights

  /** Follows the system's bars and keyboard. The web view still gets them too. */
  fun follow() {
    ViewCompat.setOnApplyWindowInsetsListener(webView) { view, insets ->
      val bars = insets.getInsets(
        WindowInsetsCompat.Type.systemBars() or WindowInsetsCompat.Type.displayCutout(),
      )
      val keyboard = insets.getInsets(WindowInsetsCompat.Type.ime())
      val density = view.resources.displayMetrics.density
      heights = listOf(bars.top, bars.bottom, keyboard.bottom)
        .joinToString(" ") { height -> ceil(height / density).toInt().toString() }
      webView.evaluateJavascript("window.kadrScreenEdgesChanged?.()", null)
      ViewCompat.onApplyWindowInsets(view, insets)
    }
  }

  companion object {
    /** The name the page finds this object by. */
    const val PAGE_NAME = "KadrScreenEdges"
  }
}
