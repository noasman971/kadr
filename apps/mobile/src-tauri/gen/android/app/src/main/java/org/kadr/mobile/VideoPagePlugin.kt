package org.kadr.mobile

import android.app.Activity
import android.util.Log
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSArray
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin
import org.schabi.newpipe.extractor.MediaFormat
import org.schabi.newpipe.extractor.NewPipe
import org.schabi.newpipe.extractor.ServiceList
import org.schabi.newpipe.extractor.localization.ContentCountry
import org.schabi.newpipe.extractor.localization.Localization
import org.schabi.newpipe.extractor.stream.AudioStream
import org.schabi.newpipe.extractor.stream.AudioTrackType
import org.schabi.newpipe.extractor.stream.DeliveryMethod
import org.schabi.newpipe.extractor.stream.StreamExtractor
import org.schabi.newpipe.extractor.stream.StreamType

/** What `readPage` is asked: the address of a video's page, and how Kadr names itself. */
@InvokeArg
class ReadPageArgs {
  lateinit var pageUrl: String
  lateinit var userAgent: String
}

/**
 * Reads what a YouTube video is and where its sound can be received (decision
 * record 0162), with NewPipeExtractor: Android runs no program that was
 * downloaded, so yt-dlp, which the computer uses, is not possible here.
 *
 * Registered from Rust (`kadr-mobile`, `video_pages.rs`), which only gives it
 * addresses written by Kadr. `readPage` answers
 * `{ "title", "author", "durationInSeconds", "licence", "isLive", "sounds": […] }`
 * or is refused with one of the codes of `VideoPageFailure`. It asks YouTube
 * alone (`YouTubeDownloader`), without any account. The only cookie is the
 * library's own answer to YouTube's consent page, the same for everybody; what
 * YouTube sends back is not kept. Choosing a sound and receiving it is Rust's work.
 */
@TauriPlugin
class VideoPagePlugin(activity: Activity) : Plugin(activity) {
  @Command
  fun readPage(invoke: Invoke) {
    val arguments = invoke.parseArgs(ReadPageArgs::class.java)
    // Several requests one after the other: away from the interface's thread.
    Thread({
      try {
        prepare(arguments.userAgent)
        val page = ServiceList.YouTube.getStreamExtractor(arguments.pageUrl)
        page.fetchPage()
        invoke.resolve(answerOf(page))
      } catch (failure: Throwable) {
        // An error too, not only an exception: YouTube's own script runs inside
        // the library, and one it cannot run must not close the app.
        val code = VideoPageFailure.codeOf(failure)
        // Not Tauri's logger, silent in a release build.
        Log.e("Kadr", "a video's page could not be read ($code)", failure)
        invoke.reject(failure.message ?: failure.javaClass.simpleName, code)
      }
    }, "video page").start()
  }

  private fun answerOf(page: StreamExtractor): JSObject {
    val type = page.streamType
    val isLive = type == StreamType.LIVE_STREAM || type == StreamType.AUDIO_LIVE_STREAM
    val sounds = JSArray()
    if (!isLive) {
      page.audioStreams.filter(::isWholeFile).forEach { sounds.put(soundOf(it)) }
    }
    return JSObject()
      .put("title", page.name)
      .put("author", page.uploaderName)
      .put("durationInSeconds", page.length)
      .put("licence", page.licence)
      .put("isLive", isLive)
      .put("sounds", sounds)
  }

  /** Whether the sound is one file at one address, not a list of pieces. */
  private fun isWholeFile(sound: AudioStream): Boolean =
    sound.isUrl && sound.deliveryMethod == DeliveryMethod.PROGRESSIVE_HTTP

  private fun soundOf(sound: AudioStream): JSObject {
    val details = sound.itagItem
    val track = sound.audioTrackType
    return JSObject()
      .put("address", sound.content)
      .put("isAac", sound.format == MediaFormat.M4A)
      .put("bitRate", sound.averageBitrate)
      .put("channelCount", details?.audioChannels ?: 0)
      // A video dubbed in other languages says which sound is its own.
      .put("isOriginal", track == null || track == AudioTrackType.ORIGINAL)
  }

  private companion object {
    private var isPrepared = false

    /** Tells the library how to ask for a page. In English: a licence is recognised by its words. */
    @Synchronized
    fun prepare(userAgent: String) {
      if (!isPrepared) {
        NewPipe.init(YouTubeDownloader(userAgent), Localization("en", "US"), ContentCountry("US"))
        isPrepared = true
      }
    }
  }
}
