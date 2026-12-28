package org.kadr.mobile

import java.io.IOException
import java.net.SocketTimeoutException
import java.net.UnknownHostException
import org.junit.Assert.assertEquals
import org.junit.Test
import org.schabi.newpipe.extractor.exceptions.ContentNotAvailableException
import org.schabi.newpipe.extractor.exceptions.ExtractionException
import org.schabi.newpipe.extractor.exceptions.ParsingException
import org.schabi.newpipe.extractor.exceptions.ReCaptchaException

/** What the user is told when a video's page could not be read. */
class VideoPageFailureTest {
  @Test
  fun aPhoneWithoutAConnectionIsSaidSo() {
    val unknown = UnknownHostException("Unable to resolve host \"www.youtube.com\"")
    assertEquals(VideoPageFailure.OFFLINE, VideoPageFailure.codeOf(unknown))
    // As the library gives it back.
    val wrapped = ExtractionException("Could not fetch the page", IOException(unknown))
    assertEquals(VideoPageFailure.OFFLINE, VideoPageFailure.codeOf(ParsingException("x", wrapped)))
  }

  @Test
  fun aSlowOrBusyYouTubeIsWorthAnotherTry() {
    for (failure in listOf(
      SocketTimeoutException("timeout"),
      IOException("the answer is too long"),
      ReCaptchaException("YouTube answers 429", "https://www.youtube.com/"),
    )) {
      assertEquals(VideoPageFailure.BUSY, VideoPageFailure.codeOf(failure))
    }
  }

  @Test
  fun aVideoThatIsNotGivenIsToldFromOneThatHasNotStarted() {
    val private = ContentNotAvailableException("Got error LOGIN_REQUIRED: \"This video is private\"")
    assertEquals(VideoPageFailure.UNAVAILABLE, VideoPageFailure.codeOf(private))
    val premiere = ContentNotAvailableException("Got error LIVE_STREAM_OFFLINE: \"Premieres in 2 hours\"")
    assertEquals(VideoPageFailure.LIVE, VideoPageFailure.codeOf(premiere))
  }

  @Test
  fun aPageThatChangedIsNotUnderstood() {
    for (failure in listOf(
      ParsingException("Could not get the name"),
      RefusedAddressException("example.com"),
      NoClassDefFoundError("java.beans.Introspector"),
    )) {
      assertEquals(VideoPageFailure.NOT_UNDERSTOOD, VideoPageFailure.codeOf(failure))
    }
  }

  @Test
  fun causesThatTurnInACircleEnd() {
    val outer = IllegalStateException("outer")
    outer.initCause(IllegalStateException("inner").initCause(outer))
    assertEquals(VideoPageFailure.NOT_UNDERSTOOD, VideoPageFailure.codeOf(outer))
  }
}
