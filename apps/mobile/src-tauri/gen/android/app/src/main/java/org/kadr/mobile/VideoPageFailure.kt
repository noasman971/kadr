package org.kadr.mobile

import java.io.IOException
import java.net.ConnectException
import java.net.NoRouteToHostException
import java.net.UnknownHostException
import org.schabi.newpipe.extractor.exceptions.ContentNotAvailableException
import org.schabi.newpipe.extractor.exceptions.ReCaptchaException
import org.schabi.newpipe.extractor.exceptions.SignInConfirmNotBotException

/**
 * Why a video's page could not be read, in the words `video_pages.rs` knows.
 * The library wraps what it meets: the first cause that says something counts.
 */
object VideoPageFailure {
  /** The phone has no connection. */
  const val OFFLINE = "offline"

  /** YouTube answers too slowly, or asks who is there. */
  const val BUSY = "busy"

  /** The video has not started yet. */
  const val LIVE = "live"

  /** The video is private, deleted, or limited to some ages or countries. */
  const val UNAVAILABLE = "unavailable"

  /** The library did not manage: YouTube's pages probably changed. */
  const val NOT_UNDERSTOOD = "notUnderstood"

  /** What YouTube says of a live or a premiere to come. */
  private const val NOT_STARTED = "LIVE_STREAM_OFFLINE"

  /** Longer chains of causes than this say nothing more. */
  private const val MOST_CAUSES = 8

  fun codeOf(failure: Throwable): String =
    generateSequence(failure) { it.cause }.take(MOST_CAUSES).firstNotNullOfOrNull(::codeOfOne)
      ?: NOT_UNDERSTOOD

  private fun codeOfOne(failure: Throwable): String? = when (failure) {
    is ReCaptchaException, is SignInConfirmNotBotException -> BUSY
    is ContentNotAvailableException ->
      if (failure.message.orEmpty().contains(NOT_STARTED)) LIVE else UNAVAILABLE
    is RefusedAddressException -> NOT_UNDERSTOOD
    is UnknownHostException, is ConnectException, is NoRouteToHostException -> OFFLINE
    // One that only wraps another leaves the answer to it.
    is IOException -> if (failure.cause is IOException) null else BUSY
    else -> null
  }
}
