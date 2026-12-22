package org.kadr.mobile

import android.app.Activity
import android.content.Intent
import android.graphics.Bitmap
import android.graphics.ImageDecoder
import android.media.ExifInterface
import android.net.Uri
import android.os.StatFs
import android.provider.OpenableColumns
import android.webkit.MimeTypeMap
import androidx.activity.result.ActivityResult
import androidx.activity.result.PickVisualMediaRequest
import androidx.activity.result.contract.ActivityResultContracts.PickMultipleVisualMedia
import androidx.activity.result.contract.ActivityResultContracts.PickVisualMedia
import app.tauri.Logger
import app.tauri.annotation.ActivityCallback
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Channel
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSArray
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin
import java.io.File
import java.io.IOException
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale

/**
 * What `pickVideo` is asked: the folder the chosen file is copied into, and
 * what to choose (`video`, `visual` for a video or a photo, `sound` for music,
 * `subtitles` for an `.srt` file).
 */
@InvokeArg
class PickVideoArgs {
  lateinit var destinationFolder: String
  var kind: String = KIND_VIDEO
}

/**
 * What `pickSeveral` is asked: the folder the chosen files are copied into, and
 * where it says how many of them are (`{ "copied": 3, "total": 21 }`).
 */
@InvokeArg
class PickSeveralArgs {
  lateinit var destinationFolder: String
  lateinit var onProgress: Channel
}

/** What `pickFile` is asked: the folder the chosen file is copied into. */
@InvokeArg
class PickFileArgs {
  lateinit var destinationFolder: String
}

/** What `freeSpace` is asked: a folder that exists. */
@InvokeArg
class FreeSpaceArgs {
  lateinit var folder: String
}

/** A video only (a new project's). */
const val KIND_VIDEO = "video"

/** A video or a photo (the editor's *Add*). */
const val KIND_VISUAL = "visual"

/** A sound (the editor's *Music*). */
const val KIND_SOUND = "sound"

/** An `.srt` subtitle file (the subtitles sheet's *Import*, decision record 0143). */
const val KIND_SUBTITLES = "subtitles"

/**
 * The types an `.srt` file is given: file managers and cloud apps know no
 * single one, and many call it plain text or bytes. The name is checked
 * after the copy (`subtitle_file_commands.rs`).
 */
private val SUBTITLE_FILE_TYPES = arrayOf("application/x-subrip", "text/plain", "application/octet-stream")

/**
 * Lets the user choose a video or a photo with the system's photo picker, or a
 * sound with its file picker, and copies it into the app's own folder
 * (decision records 0048 and 0141): Kadr's engine and its projects name media
 * by path, and the pickers only give a `content://` address, readable while the
 * app runs. Neither needs a permission. A photo the engine would read wrong
 * (HEIC, or a camera's JPEG stored on its side with an EXIF orientation) is
 * copied as an upright JPEG instead.
 *
 * Registered from Rust (`kadr-mobile`, `media_picker.rs`), which calls
 * `pickVideo` and waits for its answer: `{ "path": "…" }`, or `{}` when the
 * user closed the picker without choosing. `pickSeveral` lets several videos and
 * photos be chosen, numbered in the order they are tapped (decision record
 * 0146), and answers `{ "names": ["…"], "failedCount": 0 }`. `pickFile` does the same with the
 * system's file picker, for any file (a colour look, phase 9n), kept under its
 * own name as it is.
 */
@TauriPlugin
class MediaPickerPlugin(private val activity: Activity) : Plugin(activity) {
  @Command
  fun pickVideo(invoke: Invoke) {
    try {
      val kind = invoke.parseArgs(PickVideoArgs::class.java).kind
      val intent = if (kind == KIND_SOUND) {
        // Music lives in documents, not in the gallery: the system's file
        // picker, which needs no permission either.
        Intent(Intent.ACTION_OPEN_DOCUMENT).apply {
          addCategory(Intent.CATEGORY_OPENABLE)
          type = "audio/*"
        }
      } else if (kind == KIND_SUBTITLES) {
        Intent(Intent.ACTION_OPEN_DOCUMENT).apply {
          addCategory(Intent.CATEGORY_OPENABLE)
          type = "*/*"
          putExtra(Intent.EXTRA_MIME_TYPES, SUBTITLE_FILE_TYPES)
        }
      } else {
        // AndroidX opens the photo picker where the phone has one, and the
        // document picker on older phones.
        val shown = if (kind == KIND_VISUAL) PickVisualMedia.ImageAndVideo else PickVisualMedia.VideoOnly
        PickVisualMedia().createIntent(activity, PickVisualMediaRequest(shown))
      }
      startActivityForResult(invoke, intent, "videoPicked")
    } catch (exception: Exception) {
      invoke.reject(exception.message ?: "the photo picker could not open")
    }
  }

  @Command
  fun pickSeveral(invoke: Invoke) {
    try {
      val request = PickVisualMediaRequest.Builder()
        .setMediaType(PickVisualMedia.ImageAndVideo)
        // The picker numbers the chosen ones: the order of the clips.
        .setOrderedSelection(true)
        .build()
      startActivityForResult(invoke, PickMultipleVisualMedia().createIntent(activity, request), "severalPicked")
    } catch (exception: Exception) {
      invoke.reject(exception.message ?: "the photo picker could not open")
    }
  }

  @ActivityCallback
  fun severalPicked(invoke: Invoke, result: ActivityResult) {
    val uris = PickMultipleVisualMedia().parseResult(result.resultCode, result.data)
    if (uris.isEmpty()) {
      invoke.resolve(JSObject())
      return
    }
    val arguments = invoke.parseArgs(PickSeveralArgs::class.java)
    fun report(copied: Int) {
      arguments.onProgress.send(JSObject().put("copied", copied).put("total", uris.size))
    }
    report(0)
    // Phone videos can weigh gigabytes: copy them away from the interface's thread.
    Thread {
      val names = JSArray()
      var firstFailure: String? = null
      uris.forEachIndexed { index, uri ->
        try {
          names.put(copyIntoFolder(uri, File(arguments.destinationFolder)).name)
        } catch (exception: Exception) {
          // The others are still wanted: this one is counted, and told.
          Logger.error("Kadr: a chosen file could not be copied: ${exception.message}")
          firstFailure = firstFailure ?: exception.message ?: "a chosen file could not be copied"
        }
        report(index + 1)
      }
      if (names.length() == 0) {
        invoke.reject(firstFailure ?: "the chosen files could not be copied")
      } else {
        invoke.resolve(JSObject().put("names", names).put("failedCount", uris.size - names.length()))
      }
    }.start()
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

  /**
   * The bytes the app can still write on the storage `folder` is on
   * (`{ "bytes": 123 }`): proxies are not made when it is nearly full
   * (`proxy_maker.rs`).
   */
  @Command
  fun freeSpace(invoke: Invoke) {
    try {
      val folder = invoke.parseArgs(FreeSpaceArgs::class.java).folder
      invoke.resolve(JSObject().put("bytes", StatFs(folder).availableBytes))
    } catch (exception: Exception) {
      invoke.reject(exception.message ?: "the free space could not be read")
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
    val arguments = invoke.parseArgs(PickVideoArgs::class.java)
    // A phone video can weigh gigabytes: copy it away from the interface's thread.
    Thread {
      try {
        val copy = copyIntoFolder(uri, File(arguments.destinationFolder))
        invoke.resolve(JSObject().put("path", copy.absolutePath))
      } catch (exception: Exception) {
        Logger.error("Kadr: the chosen video could not be copied: ${exception.message}")
        invoke.reject(exception.message ?: "the chosen video could not be copied")
      }
    }.start()
  }

  /**
   * Copies the content at `uri` into `folder` and returns the copy: as it is
   * under `plainName` when one is given (any file), or else under its own name,
   * a photo the engine would read wrong rewritten as an upright JPEG.
   */
  private fun copyIntoFolder(uri: Uri, folder: File, plainName: String? = null): File {
    if (!folder.isDirectory && !folder.mkdirs()) {
      throw IOException("the folder ${folder.absolutePath} could not be created")
    }
    val type = activity.contentResolver.getType(uri) ?: ""
    val isRewritten =
      plainName == null && type.startsWith("image/") && (type !in PHOTO_TYPES_READ_AS_THEY_ARE || isTurnedByExif(uri))
    val name = plainName ?: fileNameOf(uri)
    val copy = freeFileIn(folder, if (isRewritten) "${name.substringBeforeLast('.')}.jpg" else name)
    // Written under another name first: a copy cut short (no space left) never
    // looks like a video.
    val partial = File(folder, "${copy.name}.part")
    try {
      if (isRewritten) {
        writeUprightJpeg(uri, partial)
      } else {
        val input = activity.contentResolver.openInputStream(uri)
          ?: throw IOException("the chosen file could not be read")
        input.use { source -> partial.outputStream().use { source.copyTo(it, COPY_BUFFER_SIZE) } }
      }
      if (!partial.renameTo(copy)) {
        throw IOException("the copy could not be named ${copy.name}")
      }
    } finally {
      partial.delete()
    }
    return copy
  }

  /**
   * Whether the photo's EXIF data asks for it to be turned or mirrored: Kadr's
   * engine draws a photo's pixels as they are stored (`still_image.rs`).
   */
  private fun isTurnedByExif(uri: Uri): Boolean =
    try {
      activity.contentResolver.openInputStream(uri)?.use { input ->
        val orientation = ExifInterface(input)
          .getAttributeInt(ExifInterface.TAG_ORIENTATION, ExifInterface.ORIENTATION_NORMAL)
        orientation != ExifInterface.ORIENTATION_NORMAL && orientation != ExifInterface.ORIENTATION_UNDEFINED
      } ?: false
    } catch (exception: IOException) {
      false
    }

  /**
   * Decodes the photo upright (`ImageDecoder` applies its EXIF orientation),
   * at most `LARGEST_PHOTO_SIDE` pixels on its longer side, and writes it into
   * `destination` as a JPEG.
   */
  private fun writeUprightJpeg(uri: Uri, destination: File) {
    val source = ImageDecoder.createSource(activity.contentResolver, uri)
    val bitmap = ImageDecoder.decodeBitmap(source) { decoder, info, _ ->
      val longest = maxOf(info.size.width, info.size.height)
      if (longest > LARGEST_PHOTO_SIDE) {
        val scale = LARGEST_PHOTO_SIDE.toDouble() / longest
        decoder.setTargetSize(
          (info.size.width * scale).toInt().coerceAtLeast(1),
          (info.size.height * scale).toInt().coerceAtLeast(1),
        )
      }
      decoder.allocator = ImageDecoder.ALLOCATOR_SOFTWARE
    }
    try {
      destination.outputStream().use { output ->
        if (!bitmap.compress(Bitmap.CompressFormat.JPEG, JPEG_QUALITY, output)) {
          throw IOException("the photo could not be written")
        }
      }
    } finally {
      bitmap.recycle()
    }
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
    val readableStem = if (stem.all { it.isDigit() }) importedName(uri) else stem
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

  /** A name like the phone's camera gives its videos and photos, from the moment of the import. */
  private fun importedName(uri: Uri): String {
    val isPhoto = activity.contentResolver.getType(uri)?.startsWith("image/") == true
    val prefix = if (isPhoto) "IMG_" else "VID_"
    return prefix + SimpleDateFormat("yyyyMMdd_HHmmss", Locale.ROOT).format(Date())
  }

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

    /** Photos Kadr's engine reads itself (`still_image.rs`); others are rewritten as JPEG. */
    val PHOTO_TYPES_READ_AS_THEY_ARE = setOf("image/jpeg", "image/png", "image/webp")

    /** A rewritten photo's longer side at most, in pixels: twice a 4K frame's height. */
    const val LARGEST_PHOTO_SIDE = 4320

    const val JPEG_QUALITY = 95
  }
}
