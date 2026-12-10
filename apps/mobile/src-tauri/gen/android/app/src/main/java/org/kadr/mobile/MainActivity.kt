package org.kadr.mobile

import android.content.res.Configuration
import android.os.Bundle
import android.view.WindowManager
import androidx.activity.enableEdgeToEdge

class MainActivity : TauriActivity() {
  override fun onCreate(savedInstanceState: Bundle?) {
    enableEdgeToEdge()
    super.onCreate(savedInstanceState)
    // A measurement runs for a minute or more without a touch: a phone turning
    // its screen off meanwhile would stop the web view's animation frames, and
    // the measurement with them. Android's web view has no Screen Wake Lock API,
    // so the trial keeps the screen on while it is shown. The editor will keep
    // it on only while it plays.
    window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
  }

  // The activity handles `uiMode` changes itself (AndroidManifest.xml), so it is
  // not recreated when the system switches between light and dark: pick the
  // status and navigation bar icon colours again, or they stay dark on dark.
  override fun onConfigurationChanged(newConfig: Configuration) {
    super.onConfigurationChanged(newConfig)
    enableEdgeToEdge()
  }
}
