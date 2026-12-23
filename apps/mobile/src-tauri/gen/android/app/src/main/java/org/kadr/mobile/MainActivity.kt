package org.kadr.mobile

import android.content.res.Configuration
import android.graphics.Color
import android.os.Bundle
import android.webkit.WebView
import androidx.activity.OnBackPressedCallback
import androidx.activity.SystemBarStyle
import androidx.activity.enableEdgeToEdge

class MainActivity : TauriActivity() {
  private var screenEdges: ScreenEdges? = null

  override fun onCreate(savedInstanceState: Bundle?) {
    drawBehindDarkBars()
    super.onCreate(savedInstanceState)
  }

  // The page asks for its vibrations directly: through Rust and a plugin, a
  // tick would come after the line it goes with (decision record 0147). It says
  // directly too when the screen must stay on, and asks what the bars cover.
  override fun onWebViewCreate(webView: WebView) {
    super.onWebViewCreate(webView)
    webView.addJavascriptInterface(HapticFeedback(webView), HapticFeedback.PAGE_NAME)
    webView.addJavascriptInterface(PhoneScreen(this), PhoneScreen.PAGE_NAME)
    val edges = ScreenEdges(this, webView)
    webView.addJavascriptInterface(edges, ScreenEdges.PAGE_NAME)
    edges.follow()
    screenEdges = edges
    PickMark.forgetPage()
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

  // The activity handles configuration changes itself (AndroidManifest.xml), so
  // it is not recreated, and the page not started again in the middle of an
  // edit or an export, when the font or display size changes, nor when the
  // system switches between light and dark. After that last one, ask for the
  // light icons again, or they may turn dark on the app's black. After the
  // others, the bars may cover more or less of the page.
  override fun onConfigurationChanged(newConfig: Configuration) {
    super.onConfigurationChanged(newConfig)
    drawBehindDarkBars()
    screenEdges?.askAgain()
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
