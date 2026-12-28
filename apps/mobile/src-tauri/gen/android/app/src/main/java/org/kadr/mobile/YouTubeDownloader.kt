package org.kadr.mobile

import java.io.ByteArrayOutputStream
import java.io.IOException
import java.io.InputStream
import java.net.HttpURLConnection
import java.net.URL
import org.schabi.newpipe.extractor.downloader.Downloader
import org.schabi.newpipe.extractor.downloader.Request
import org.schabi.newpipe.extractor.downloader.Response
import org.schabi.newpipe.extractor.exceptions.ReCaptchaException

/** An address that is not YouTube's was asked for. */
class RefusedAddressException(host: String) : IOException("$host is not a site of YouTube")

/**
 * Asks YouTube what NewPipeExtractor needs, and nobody else: every address, and
 * each one a redirection leads to, is checked first. Nothing is said of the user;
 * no cookie is kept from one request to the next.
 */
class YouTubeDownloader(private val userAgent: String) : Downloader() {
  @Throws(IOException::class, ReCaptchaException::class)
  override fun execute(request: Request): Response {
    var address = URL(request.url())
    repeat(MOST_REDIRECTIONS + 1) {
      if (!isYouTube(address)) {
        throw RefusedAddressException(address.host)
      }
      val connection = address.openConnection() as HttpURLConnection
      try {
        send(connection, request)
        val status = connection.responseCode
        val nextAddress = connection.getHeaderField("Location")
        if (status in REDIRECTIONS && nextAddress != null) {
          address = URL(address, nextAddress)
        } else {
          if (status == TOO_MANY_REQUESTS) {
            throw ReCaptchaException("YouTube answers $status", address.toString())
          }
          return answerOf(connection, address)
        }
      } finally {
        connection.disconnect()
      }
    }
    throw IOException("too many redirections")
  }

  private fun send(connection: HttpURLConnection, request: Request) {
    connection.connectTimeout = LONGEST_WAIT_IN_MILLISECONDS
    connection.readTimeout = LONGEST_WAIT_IN_MILLISECONDS
    // Followed by `execute`, which checks where they lead.
    connection.instanceFollowRedirects = false
    connection.useCaches = false
    connection.requestMethod = request.httpMethod()
    connection.setRequestProperty("User-Agent", userAgent)
    // The library's own headers count more, the name it gives a request included.
    request.headers().forEach { (name, values) ->
      connection.setRequestProperty(name, values.joinToString(", "))
    }
    request.dataToSend()?.let { data ->
      connection.doOutput = true
      connection.setFixedLengthStreamingMode(data.size)
      connection.outputStream.use { it.write(data) }
    }
  }

  private fun answerOf(connection: HttpURLConnection, address: URL): Response {
    val status = connection.responseCode
    val body = if (status >= FIRST_ERROR) connection.errorStream else connection.inputStream
    // The line of the status has no name.
    val headers = connection.headerFields.filterKeys { it != null }
    val text = body?.use(::readText).orEmpty()
    return Response(status, connection.responseMessage, headers, text, address.toString())
  }

  private fun readText(body: InputStream): String {
    val bytes = ByteArrayOutputStream()
    val buffer = ByteArray(BUFFER_SIZE)
    while (true) {
      val count = body.read(buffer)
      if (count < 0) {
        return bytes.toString(Charsets.UTF_8.name())
      }
      bytes.write(buffer, 0, count)
      if (bytes.size() > LARGEST_ANSWER) {
        throw IOException("the answer is too long")
      }
    }
  }

  companion object {
    private const val MOST_REDIRECTIONS = 4
    private val REDIRECTIONS = setOf(301, 302, 303, 307, 308)
    private const val TOO_MANY_REQUESTS = 429
    private const val FIRST_ERROR = 400
    private const val LONGEST_WAIT_IN_MILLISECONDS = 15_000
    private const val BUFFER_SIZE = 64 * 1024

    /** The largest known, YouTube's player, has 3 MB. */
    private const val LARGEST_ANSWER = 16 * 1024 * 1024

    /** Whether `address` is one of YouTube's own, in `https`. */
    fun isYouTube(address: URL): Boolean {
      val host = address.host.lowercase()
      return address.protocol == "https" &&
        address.userInfo == null &&
        (address.port == -1 || address.port == address.defaultPort) &&
        (host == "youtube.com" || host.endsWith(".youtube.com") || host == "youtubei.googleapis.com")
    }
  }
}
