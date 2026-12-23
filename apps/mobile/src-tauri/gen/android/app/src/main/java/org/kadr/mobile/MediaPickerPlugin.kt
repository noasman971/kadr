package org.kadr.mobile

import android.app.Activity
import android.content.Intent
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.ColorSpace
import android.graphics.ImageDecoder
import android.media.ExifInterface
import android.net.Uri
import android.os.StatFs
import android.provider.OpenableColumns
import android.system.ErrnoException
import android.system.OsConstants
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
import java.io.InputStream
import java.io.OutputStream
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale
import java.util.concurrent.atomic.AtomicInteger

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
 * (HEIC, or a camera's JPEG stored on its side with an EXIF orientation), or
 * too large for a phone (`PhotoSizes`), is written again instead: an upright
 * JPEG, or a PNG when it is transparent.
 *
 * Registered from Rust (`kadr-mobile`, `media_picker.rs`), which calls
 * `pickVideo` and waits for its answer: `{ "path": "…" }`, or `{}` when the
 * user closed the picker without choosing. `pickSeveral` lets several videos and
 * photos be chosen, numbered in the order they are tapped (decision record
 * 0146), and answers `{ "names": ["…"], "failedCount": 0, "noSpaceCount": 0 }`
 * (the files not copied, and how many of them for want of space). `pickFile`
 * does the same with the system's file picker, for any file (a colour look,
 * phase 9n), kept under its own name as it is.
 *
 * A call whose copies failed is refused with the code `STORAGE_FULL` when the
 * phone has no space left for them.
 *
 * `stopCopies` gives up every copy under way, for a page that no longer waits
 * for them: what was copied is deleted, and the call that asked is refused with
 * the code `COPY_STOPPED`. `takeLostPick` is what a page asks when it starts
 * (`PickMark`).
 */
@TauriPlugin
class MediaPickerPlugin(private val activity: Activity) : Plugin(activity) {
  /** Goes up each time the copies under way are given up: a copy started in an older round stops. */
  private val copyRound = AtomicInteger(0)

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
      openPicker(invoke, intent, "videoPicked")
    } catch (exception: Exception) {
      refuse(invoke, exception, "the photo picker could not open")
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
      openPicker(invoke, PickMultipleVisualMedia().createIntent(activity, request), "severalPicked")
    } catch (exception: Exception) {
      refuse(invoke, exception, "the photo picker could not open")
    }
  }

  @ActivityCallback
  fun severalPicked(invoke: Invoke, result: ActivityResult) {
    val uris = PickMultipleVisualMedia().parseResult(result.resultCode, result.data)
    if (uris.isEmpty()) {
      answer(invoke, JSObject())
      return
    }
    val arguments = invoke.parseArgs(PickSeveralArgs::class.java)
    val round = copyRound.get()
    fun report(copied: Int) {
      arguments.onProgress.send(JSObject().put("copied", copied).put("total", uris.size))
    }
    report(0)
    // Phone videos can weigh gigabytes: copy them away from the interface's thread.
    Thread {
      val copies = mutableListOf<File>()
      try {
        val failures = mutableListOf<Exception>()
        uris.forEachIndexed { index, uri ->
          try {
            copies.add(copyIntoFolder(uri, File(arguments.destinationFolder), round))
          } catch (stopped: CopyStoppedException) {
            throw stopped
          } catch (exception: Exception) {
            // The others are still wanted: this one is counted, and told.
            Logger.error("Kadr: a chosen file could not be copied: ${exception.message}")
            failures.add(exception)
          }
          report(index + 1)
        }
        if (copies.isEmpty()) {
          throw failures.firstOrNull { it is StorageFullException } ?: failures.first()
        }
        checkIsStillWanted(round)
        val names = JSArray().apply { copies.forEach { put(it.name) } }
        answer(
          invoke,
          JSObject()
            .put("names", names)
            .put("failedCount", failures.size)
            .put("noSpaceCount", failures.count { it is StorageFullException })
        )
      } catch (exception: Exception) {
        // Nobody will use the copies of a pick given up.
        copies.forEach { it.delete() }
        refuse(invoke, exception, "the chosen files could not be copied")
      }
    }.start()
  }

  /** Gives up the copies under way: the page that asked for them no longer waits. */
  @Command
  fun stopCopies(invoke: Invoke) {
    copyRound.incrementAndGet()
    invoke.resolve(JSObject())
  }

  /**
   * Whether files were being chosen or copied for a page that was closed
   * meanwhile (`{ "isLost": true }`), asked by a page that starts: it waits for
   * no copy yet, so those still under way stop.
   */
  @Command
  fun takeLostPick(invoke: Invoke) {
    copyRound.incrementAndGet()
    invoke.resolve(JSObject().put("isLost", PickMark.take(activity)))
  }

  @Command
  fun pickFile(invoke: Invoke) {
    try {
      // A `.cube` file has no type of its own: every file is offered.
      val intent = Intent(Intent.ACTION_OPEN_DOCUMENT).apply {
        addCategory(Intent.CATEGORY_OPENABLE)
        type = "*/*"
      }
      openPicker(invoke, intent, "filePicked")
    } catch (exception: Exception) {
      refuse(invoke, exception, "the file picker could not open")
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
      answer(invoke, JSObject())
      return
    }
    val folder = File(invoke.parseArgs(PickFileArgs::class.java).destinationFolder)
    copyChosenFile(invoke) { round -> copyIntoFolder(uri, folder, round, plainFileNameOf(uri)) }
  }

  @ActivityCallback
  fun videoPicked(invoke: Invoke, result: ActivityResult) {
    val uri = result.data?.data
    if (result.resultCode != Activity.RESULT_OK || uri == null) {
      answer(invoke, JSObject())
      return
    }
    val folder = File(invoke.parseArgs(PickVideoArgs::class.java).destinationFolder)
    copyChosenFile(invoke) { round -> copyIntoFolder(uri, folder, round) }
  }

  /** Runs `copy` away from the interface's thread (a phone video can weigh gigabytes) and answers the copy's path. */
  private fun copyChosenFile(invoke: Invoke, copy: (round: Int) -> File) {
    val round = copyRound.get()
    Thread {
      try {
        answer(invoke, JSObject().put("path", copy(round).absolutePath))
      } catch (exception: Exception) {
        refuse(invoke, exception, "the chosen file could not be copied")
      }
    }.start()
  }

  /** Opens a picker; the page's wait for its files is remembered until `answer` or `refuse`. */
  private fun openPicker(invoke: Invoke, picker: Intent, callbackName: String) {
    PickMark.put(activity, invoke.id)
    startActivityForResult(invoke, picker, callbackName)
  }

  private fun answer(invoke: Invoke, result: JSObject) {
    PickMark.clear(activity, invoke.id)
    invoke.resolve(result)
  }

  private fun refuse(invoke: Invoke, exception: Exception, whatFailed: String) {
    PickMark.clear(activity, invoke.id)
    if (exception is CopyStoppedException) {
      invoke.reject(exception.message, COPY_STOPPED)
      return
    }
    Logger.error("Kadr: $whatFailed: ${exception.message}")
    if (exception is StorageFullException) {
      invoke.reject(exception.message, STORAGE_FULL)
    } else {
      invoke.reject(exception.message ?: whatFailed)
    }
  }

  /** Throws when the copies of `round` were given up. */
  private fun checkIsStillWanted(round: Int) {
    if (round != copyRound.get()) {
      throw CopyStoppedException()
    }
  }

  /**
   * Copies the content at `uri` into `folder` and returns the copy: as it is
   * under `plainName` when one is given (any file), or else under its own name,
   * a photo the engine would read wrong or too large for a phone written again.
   * Stops as soon as the copies of `round` are given up.
   */
  private fun copyIntoFolder(uri: Uri, folder: File, round: Int, plainName: String? = null): File {
    if (!folder.isDirectory && !folder.mkdirs()) {
      throw IOException("the folder ${folder.absolutePath} could not be created")
    }
    checkIsStillWanted(round)
    val type = activity.contentResolver.getType(uri) ?: ""
    val name = plainName ?: fileNameOf(uri, type)
    val photo = if (plainName == null && type.startsWith(IMAGE_TYPES)) photoToWriteAgain(uri, type) else null
    try {
      return when {
        photo == null -> writeCopy(folder, name) { target ->
          val input = activity.contentResolver.openInputStream(uri)
            ?: throw IOException("the chosen file could not be read")
          input.use { source -> copyWhileWanted(source, target, round) }
        }
        photo.hasAlpha() -> writeCopy(folder, "${PickedFileNames.stemOf(name)}.png") { target ->
          writePhoto(photo, Bitmap.CompressFormat.PNG, target)
        }
        else -> writeCopy(folder, "${PickedFileNames.stemOf(name)}.jpg") { target ->
          writePhoto(photo, Bitmap.CompressFormat.JPEG, target)
        }
      }
    } finally {
      photo?.recycle()
    }
  }

  /**
   * Has `write` fill a new file of `folder` called `name`, or "name (2)" and so
   * on when it is taken. Written under another name first: a copy cut short (no
   * space left) never looks like a video.
   */
  private fun writeCopy(folder: File, name: String, write: (OutputStream) -> Unit): File {
    var partial: File? = null
    try {
      val copy = reserveNameIn(folder, name)
      partial = unfinishedFileOf(copy)
      partial.outputStream().use(write)
      if (!partial.renameTo(copy)) {
        throw IOException("the copy could not be named ${copy.name}")
      }
      return copy
    } catch (stopped: CopyStoppedException) {
      throw stopped
    } catch (exception: Exception) {
      // Asked before the unfinished copy is deleted, which gives its space back.
      throw if (isForWantOfSpace(exception, folder)) StorageFullException(exception) else exception
    } finally {
      partial?.delete()
    }
  }

  /**
   * Whether a copy into `folder` failed with `exception` because the storage is
   * full: the system says so, or hardly anything is left there (a photo written
   * again fails without saying why).
   */
  private fun isForWantOfSpace(exception: Exception, folder: File): Boolean {
    val isSaid = generateSequence<Throwable>(exception) { it.cause }
      .any { it is ErrnoException && (it.errno == OsConstants.ENOSPC || it.errno == OsConstants.EDQUOT) }
    return isSaid || StatFs(folder.path).availableBytes < COPY_BUFFER_SIZE
  }

  /** The file a copy that will be `copy` is written into. */
  private fun unfinishedFileOf(copy: File) = File(copy.parentFile, "${copy.name}${PickedFileNames.UNFINISHED_SUFFIX}")

  /**
   * The first free name for `name` in `folder`, kept by making its unfinished
   * file at once: two copies can run together (one just given up, one of the
   * next project), and must never write the same file.
   */
  @Synchronized
  private fun reserveNameIn(folder: File, name: String): File {
    val copy = freeFileIn(folder, name)
    if (!unfinishedFileOf(copy).createNewFile()) {
      throw IOException("the copy ${copy.name} could not be started")
    }
    return copy
  }

  /** Copies `source` into `target`, stopping between two buffers once the copies of `round` are given up. */
  private fun copyWhileWanted(source: InputStream, target: OutputStream, round: Int) {
    val buffer = ByteArray(COPY_BUFFER_SIZE)
    while (true) {
      checkIsStillWanted(round)
      val count = source.read(buffer)
      if (count < 0) {
        return
      }
      target.write(buffer, 0, count)
    }
  }

  /**
   * The photo at `uri` upright and at the size it is kept at, when the engine
   * cannot take the file as it is; `null` when it can. Only the file's header
   * is read to tell.
   */
  private fun photoToWriteAgain(uri: Uri, type: String): Bitmap? {
    val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
    activity.contentResolver.openInputStream(uri)?.use { BitmapFactory.decodeStream(it, null, bounds) }
    val isKeptWhole = PhotoSizes.scaleOf(bounds.outWidth, bounds.outHeight) == 1.0
    return if (type in PHOTO_TYPES_READ_AS_THEY_ARE && isKeptWhole && !isTurnedByExif(uri)) {
      null
    } else {
      decodeUprightPhoto(uri)
    }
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
   * Decodes the photo upright (`ImageDecoder` applies its EXIF orientation), at
   * the size photos are kept at (`PhotoSizes`), in the colours the engine reads
   * a photo in (sRGB). A large photo is never decoded whole: told its final size
   * before it starts, the decoder skips pixels as `inSampleSize` would.
   */
  private fun decodeUprightPhoto(uri: Uri): Bitmap {
    val source = ImageDecoder.createSource(activity.contentResolver, uri)
    try {
      return ImageDecoder.decodeBitmap(source) { decoder, info, _ ->
        val scale = PhotoSizes.scaleOf(info.size.width, info.size.height)
        if (scale < 1.0) {
          decoder.setTargetSize(
            PhotoSizes.scaled(info.size.width, scale),
            PhotoSizes.scaled(info.size.height, scale),
          )
        }
        decoder.setTargetColorSpace(ColorSpace.get(ColorSpace.Named.SRGB))
        decoder.allocator = ImageDecoder.ALLOCATOR_SOFTWARE
      }
    } catch (error: OutOfMemoryError) {
      throw IOException("the photo is too large for this phone's memory")
    }
  }

  private fun writePhoto(photo: Bitmap, format: Bitmap.CompressFormat, target: OutputStream) {
    if (!photo.compress(format, PHOTO_QUALITY, target)) {
      throw IOException("the photo could not be written")
    }
  }

  /** The name the picker gives the file; empty when it gives none. */
  private fun shownNameOf(uri: Uri): String =
    activity.contentResolver
      .query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)
      ?.use { cursor -> if (cursor.moveToFirst()) cursor.getString(0) else null }
      ?: ""

  /** The name the picker gives, made safe for a file, with an extension. */
  private fun fileNameOf(uri: Uri, type: String): String {
    val name = PickedFileNames.safe(shownNameOf(uri))
    val extension = PickedFileNames.extensionOf(name).ifEmpty { extensionOf(type) }
    val stem = PickedFileNames.stemOf(name)
    // The photo picker hides the file's own name and gives its number in the
    // gallery ("34.mp4"), which would name the project "34". A song really can
    // be called "01".
    val isNumberInGallery = type.startsWith(IMAGE_TYPES) || type.startsWith(VIDEO_TYPES)
    val isUnnamed = stem.isEmpty() || (isNumberInGallery && stem.all { it.isDigit() })
    return "${if (isUnnamed) importedName(type) else stem}.$extension"
  }

  /** The name the picker gives, made safe for a file; `file` when it gives none. */
  private fun plainFileNameOf(uri: Uri): String = PickedFileNames.safe(shownNameOf(uri)).ifEmpty { "file" }

  /** The extension of files of `type`, `mp4` when it has none. */
  private fun extensionOf(type: String): String =
    MimeTypeMap.getSingleton().getExtensionFromMimeType(type) ?: "mp4"

  /** A name like the phone's camera gives its videos and photos, from the moment of the import. */
  private fun importedName(type: String): String {
    val prefix = when {
      type.startsWith(IMAGE_TYPES) -> "IMG_"
      type.startsWith(SOUND_TYPES) -> "AUD_"
      else -> "VID_"
    }
    return prefix + SimpleDateFormat("yyyyMMdd_HHmmss", Locale.ROOT).format(Date())
  }

  /** `name` in `folder`, or "name (2)", "name (3)"… when a file or a copy under way has it. */
  private fun freeFileIn(folder: File, name: String): File {
    val dot = name.lastIndexOf('.')
    val stem = if (dot > 0) name.substring(0, dot) else name
    val extension = if (dot > 0) name.substring(dot) else ""
    var candidate = File(folder, name)
    var number = 2
    while (candidate.exists() || unfinishedFileOf(candidate).exists()) {
      candidate = File(folder, "$stem ($number)$extension")
      number += 1
    }
    return candidate
  }

  /** The page gave up the copies under way. */
  private class CopyStoppedException : IOException("the copy was stopped")

  /** The phone has no space left for a copy. */
  private class StorageFullException(cause: Exception) :
    IOException("no space is left for the copy: ${cause.message}", cause)

  private companion object {
    const val COPY_BUFFER_SIZE = 1024 * 1024

    /** Photos Kadr's engine reads itself (`still_image.rs`); others are written again. */
    val PHOTO_TYPES_READ_AS_THEY_ARE = setOf("image/jpeg", "image/png", "image/webp")

    /** A JPEG written again; a PNG loses nothing whatever it says. */
    const val PHOTO_QUALITY = 95

    /** How the types of photos, videos and sounds start. */
    const val IMAGE_TYPES = "image/"
    const val VIDEO_TYPES = "video/"
    const val SOUND_TYPES = "audio/"

    /** The code a call is refused with once its copies are given up (`media_picker.rs`). */
    const val COPY_STOPPED = "copyStopped"

    /** The code a call is refused with when the phone has no space left for its copies (`media_picker.rs`). */
    const val STORAGE_FULL = "storageFull"
  }
}
