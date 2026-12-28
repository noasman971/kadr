package org.kadr.mobile

import java.net.URL
import org.junit.Assert.assertFalse
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test
import org.schabi.newpipe.extractor.downloader.Request

/** Whom the library that reads YouTube's pages may ask. */
class YouTubeDownloaderTest {
  @Test
  fun onlyYouTubeIsAskedAndOnlyInHttps() {
    for (address in listOf(
      "https://www.youtube.com/youtubei/v1/player",
      "https://youtube.com/watch?v=aqz-KE-bpKQ",
      "https://youtubei.googleapis.com/youtubei/v1/player",
      "https://WWW.YouTube.com:443/",
    )) {
      assertTrue(address, YouTubeDownloader.isYouTube(URL(address)))
    }
    for (address in listOf(
      "http://www.youtube.com/",
      "https://notyoutube.com/",
      "https://www.youtube.com.example.com/",
      "https://www.youtube.com@example.com/",
      "https://user@www.youtube.com/",
      "https://www.youtube.com:8443/",
      "https://www.googleapis.com/",
      "https://accounts.google.com/",
      "file:///www.youtube.com/",
    )) {
      assertFalse(address, YouTubeDownloader.isYouTube(URL(address)))
    }
  }

  @Test
  fun anotherSiteIsRefusedBeforeItIsAsked() {
    val request = Request.newBuilder().get("https://example.com/").build()
    assertThrows(RefusedAddressException::class.java) {
      YouTubeDownloader("Kadr").execute(request)
    }
  }
}
