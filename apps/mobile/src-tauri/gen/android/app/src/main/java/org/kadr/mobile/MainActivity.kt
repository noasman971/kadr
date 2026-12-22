package org.kadr.mobile

import android.content.res.Configuration
import android.graphics.Color
import android.os.Bundle
import android.view.WindowManager
import android.webkit.WebView
import androidx.activity.OnBackPressedCallback
import androidx.activity.SystemBarStyle
import androidx.activity.enableEdgeToEdge

class MainActivity : TauriActivity() {
  override fun onCreate(savedInstanceState: Bundle?) {
    drawBehindDarkBars()
    super.onCreate(savedInstanceState)
    // A measurement runs for a minute or more without a touch: a phone turning
    // its screen off meanwhile would stop the web view's animation frames, and
    // the measurement with them. Android's web view has no Screen Wake Lock API,
    // so the trial keeps the screen on while it is shown. The editor will keep
    // it on only while it plays.
    window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
  }

  // The page asks for its vibrations directly: through Rust and a plugin, a
  // tick would come after the line it goes with (decision record 0147).
  override fun onWebViewCreate(webView: WebView) {
    super.onWebViewCreate(webView)
    webView.addJavascriptInterface(HapticFeedback(webView), HapticFeedback.PAGE_NAME)
    goBackInThePageFirst(webView)
  }

  // The back button closes the page's sheet, then its project (`backSteps.ts`),
  // and only then leaves the app, which stays ready to come back to. Added
  // after Tauri's own callback, it is asked before it.
  private fun goBackInThePageFirst(webView: WebView) {
    onBackPressedDispatcher.addCallback(this, object : OnBackPressedCallback(true) {
      override fun handleOnBackPressed() {
        webView.evaluateJavascript("window.kadrGoBack?.() === true") { wentBack ->
          if (wentBack != "true") {
            moveTaskToBack(true)
          }
        }
      }
    })
  }

  // The activity handles `uiMode` changes itself (AndroidManifest.xml), so it is
  // not recreated when the system switches between light and dark: ask for the
  // light icons again, or they may turn dark on the app's black.
  override fun onConfigurationChanged(newConfig: Configuration) {
    super.onConfigurationChanged(newConfig)
    drawBehindDarkBars()
  }

  // The app is always dark (decision record 0145): the status and navigation
  // bars are see-through, with light icons, whatever the system's theme.
  private fun drawBehindDarkBars() {
    enableEdgeToEdge(
      statusBarStyle = SystemBarStyle.dark(Color.TRANSPARENT),
      navigationBarStyle = SystemBarStyle.dark(Color.TRANSPARENT),
    )
  }
}
