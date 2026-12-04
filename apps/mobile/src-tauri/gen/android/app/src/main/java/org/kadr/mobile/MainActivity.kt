package org.kadr.mobile

import android.content.res.Configuration
import android.os.Bundle
import androidx.activity.enableEdgeToEdge

class MainActivity : TauriActivity() {
  override fun onCreate(savedInstanceState: Bundle?) {
    enableEdgeToEdge()
    super.onCreate(savedInstanceState)
  }

  // The activity handles `uiMode` changes itself (AndroidManifest.xml), so it is
  // not recreated when the system switches between light and dark: pick the
  // status and navigation bar icon colours again, or they stay dark on dark.
  override fun onConfigurationChanged(newConfig: Configuration) {
    super.onConfigurationChanged(newConfig)
    enableEdgeToEdge()
  }
}
