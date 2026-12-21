package org.kadr.mobile

import android.app.Activity
import android.content.Intent
import android.net.Uri
import android.provider.OpenableColumns
import android.webkit.MimeTypeMap
import androidx.activity.result.ActivityResult
import androidx.activity.result.PickVisualMediaRequest
import androidx.activity.result.contract.ActivityResultContracts.PickVisualMedia
import app.tauri.Logger
import app.tauri.annotation.ActivityCallback
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin
import java.io.File
import java.io.IOException
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale

/** What `pickVideo` is asked: the folder the chosen video is copied into. */
@InvokeArg
class PickVideoArgs {
  lateinit var destinationFolder: String
}

/** What `pickFile` is asked: the folder the chosen file is copied into. */
@InvokeArg
class PickFileArgs {
  lateinit var destinationFolder: String
}

/**
 * Lets the user choose a video with the system's photo picker and copies it
 * into the app's own folder (decision record 0048): Kadr's engine and its
 * projects name media by path, and the picker only gives a `content://`
 * address, readable while the app runs.
 *
 * Registered from Rust (`kadr-mobile`, `media_picker.rs`), which calls
 * `pickVideo` and waits for its answer: `{ "path": "…" }`, or `{}` when the
 * user closed the picker without choosing. `pickFile` does the same with the
 * system's file picker, for any file (a colour look, phase 9n), kept under its
 * own name.
 */
@TauriPlugin
class MediaPickerPlugin(private val activity: Activity) : Plugin(activity) {
  @Command
  fun pickVideo(invoke: Invoke) {
    try {
      // AndroidX opens the photo picker where the phone has one, and the
      // document picker on older phones.
      val request = PickVisualMediaRequest(PickVisualMedia.VideoOnly)
      val intent = PickVisualMedia().createIntent(activity, request)
      startActivityForResult(invoke, intent, "videoPicked")
    } catch (exception: Exception) {
      invoke.reject(exception.message ?: "the photo picker could not open")
    }
  }

  @Command
  fun pickFile(invoke: Invoke) {
    try {
      // A `.cube` file has no type of its own: every file is offered.
      val intent = Intent(Intent.ACTION_OPEN_DOCUMENT).apply {
        addCategory(Intent.CATEGORY_OPENABLE)
        type = "*/*"
      }
      startActivityForResult(invoke, intent, "filePicked")
    } catch (exception: Exception) {
      invoke.reject(exception.message ?: "the file picker could not open")
    }
  }

  @ActivityCallback
  fun filePicked(invoke: Invoke, result: ActivityResult) {
    val uri = result.data?.data
    if (result.resultCode != Activity.RESULT_OK || uri == null) {
      invoke.resolve(JSObject())
      return
    }
    val destinationFolder = invoke.parseArgs(PickFileArgs::class.java).destinationFolder
    Thread {
      try {
        val copy = copyIntoFolder(uri, File(destinationFolder), plainFileNameOf(uri))
        invoke.resolve(JSObject().put("path", copy.absolutePath))
      } catch (exception: Exception) {
        Logger.error("Kadr: the chosen file could not be copied: ${exception.message}")
        invoke.reject(exception.message ?: "the chosen file could not be copied")
      }
    }.start()
  }

  @ActivityCallback
  fun videoPicked(invoke: Invoke, result: ActivityResult) {
    val uri = result.data?.data
    if (result.resultCode != Activity.RESULT_OK || uri == null) {
      invoke.resolve(JSObject())
      return
    }
    val destinationFolder = invoke.parseArgs(PickVideoArgs::class.java).destinationFolder
    // A phone video can weigh gigabytes: copy it away from the interface's thread.
    Thread {
      try {
        val copy = copyIntoFolder(uri, File(destinationFolder), fileNameOf(uri))
        invoke.resolve(JSObject().put("path", copy.absolutePath))
      } catch (exception: Exception) {
        Logger.error("Kadr: the chosen video could not be copied: ${exception.message}")
        invoke.reject(exception.message ?: "the chosen video could not be copied")
      }
    }.start()
  }

  /** Copies the content at `uri` into `folder` as `name` (numbered when taken), and returns the copy. */
  private fun copyIntoFolder(uri: Uri, folder: File, name: String): File {
    if (!folder.isDirectory && !folder.mkdirs()) {
      throw IOException("the folder ${folder.absolutePath} could not be created")
    }
    val copy = freeFileIn(folder, name)
    // Written under another name first: a copy cut short (no space left) never
    // looks like a video.
    val partial = File(folder, "${copy.name}.part")
    try {
      val input = activity.contentResolver.openInputStream(uri)
        ?: throw IOException("the chosen video could not be read")
      input.use { source -> partial.outputStream().use { source.copyTo(it, COPY_BUFFER_SIZE) } }
      if (!partial.renameTo(copy)) {
        throw IOException("the copy could not be named ${copy.name}")
      }
    } finally {
      partial.delete()
    }
    return copy
  }

  /** The name the picker gives, made safe for a file, with an extension. */
  private fun fileNameOf(uri: Uri): String {
    val shownName = activity.contentResolver
      .query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)
      ?.use { cursor -> if (cursor.moveToFirst()) cursor.getString(0) else null }
    val safeName = (shownName ?: "")
      .replace(Regex("[^A-Za-z0-9._ -]"), "_")
      .trim()
    val stem = safeName.substringBeforeLast('.').trim()
    val extension = if (safeName.contains('.')) safeName.substringAfterLast('.') else extensionOf(uri)
    // The photo picker hides the file's own name and gives its number in the
    // gallery ("34.mp4"), which would name the project "34".
    val readableStem = if (stem.all { it.isDigit() }) importedVideoName() else stem
    return "$readableStem.${extension.ifEmpty { "mp4" }}"
  }

  /** The name the picker gives, made safe for a file; `file` when it gives none. */
  private fun plainFileNameOf(uri: Uri): String {
    val shownName = activity.contentResolver
      .query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)
      ?.use { cursor -> if (cursor.moveToFirst()) cursor.getString(0) else null }
    return (shownName ?: "")
      .replace(Regex("[^A-Za-z0-9._ -]"), "_")
      .trim()
      .ifEmpty { "file" }
  }

  /** The extension of the content's type, `mp4` when it has none. */
  private fun extensionOf(uri: Uri): String =
    activity.contentResolver.getType(uri)
      ?.let { MimeTypeMap.getSingleton().getExtensionFromMimeType(it) }
      ?: "mp4"

  /** A name like the phone's camera gives its videos, from the moment of the import. */
  private fun importedVideoName(): String =
    "VID_" + SimpleDateFormat("yyyyMMdd_HHmmss", Locale.ROOT).format(Date())

  /** `name` in `folder`, or "name (2)", "name (3)"… when it is taken. */
  private fun freeFileIn(folder: File, name: String): File {
    val dot = name.lastIndexOf('.')
    val stem = if (dot > 0) name.substring(0, dot) else name
    val extension = if (dot > 0) name.substring(dot) else ""
    var candidate = File(folder, name)
    var number = 2
    while (candidate.exists()) {
      candidate = File(folder, "$stem ($number)$extension")
      number += 1
    }
    return candidate
  }

  private companion object {
    const val COPY_BUFFER_SIZE = 1024 * 1024
  }
}
