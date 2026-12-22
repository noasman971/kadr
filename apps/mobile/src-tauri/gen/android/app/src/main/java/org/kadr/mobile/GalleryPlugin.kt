package org.kadr.mobile

import android.Manifest
import android.app.Activity
import android.content.ClipData
import android.content.ContentValues
import android.content.Intent
import android.media.MediaScannerConnection
import android.net.Uri
import android.os.Build
import android.os.Environment
import android.provider.MediaStore
import androidx.annotation.RequiresApi
import androidx.core.content.FileProvider
import app.tauri.Logger
import app.tauri.PermissionState
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.Permission
import app.tauri.annotation.PermissionCallback
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin
import java.io.File
import java.io.IOException
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale

/**
 * What `publishVideo` is asked: the finished export in the app's folder, and
 * whether Android 9's question may be asked now (not for an export of an earlier
 * run, which nobody waits for).
 */
@InvokeArg
class PublishVideoArgs {
  lateinit var filePath: String
  var asksPermission: Boolean = true
}

/** What `shareVideo` is asked: the gallery's entry, or else a file of the app's folder. */
@InvokeArg
class ShareVideoArgs {
  var galleryUri: String? = null
  var filePath: String? = null
  lateinit var chooserTitle: String
}

/**
 * Puts a finished export where the phone's user finds it (decision record
 * 0049): the gallery, through `MediaStore`, and the system's share sheet. A
 * video (MP4) goes to the phone's videos, a sound exported alone (MP3) to its
 * music, a GIF or a still picture (PNG, JPEG) to its pictures (decision record
 * 0152).
 *
 * Registered from Rust (`kadr-mobile`, `gallery.rs`), which calls
 * `publishVideo` and `shareVideo` and waits for their answers.
 */
@TauriPlugin(
  permissions = [
    Permission(
      strings = [Manifest.permission.WRITE_EXTERNAL_STORAGE],
      alias = GalleryPlugin.STORAGE_PERMISSION
    )
  ]
)
class GalleryPlugin(private val activity: Activity) : Plugin(activity) {
  /**
   * Moves the export into the gallery's `Movies/Kadr` folder (`Music/Kadr` for
   * an MP3, `Pictures/Kadr` for a GIF or a picture): copied into a pending entry of `MediaStore` (no permission is
   * needed for the app's own entries from Android 10 on), published, then
   * deleted from the app's folder. Answers `{ "uri", "folder", "name" }`.
   *
   * On Android 9, writing there needs the storage permission, asked for at the
   * first export (decision record 0144). Refused, the answer is `{}`: the
   * export stays in the app's folder and can be shared from there.
   */
  @Command
  fun publishVideo(invoke: Invoke) {
    if (Build.VERSION.SDK_INT < Build.VERSION_CODES.Q &&
      getPermissionState(STORAGE_PERMISSION) != PermissionState.GRANTED
    ) {
      if (invoke.parseArgs(PublishVideoArgs::class.java).asksPermission) {
        requestPermissionForAlias(STORAGE_PERMISSION, invoke, "publishOnceAnswered")
      } else {
        invoke.resolve(JSObject())
      }
      return
    }
    publish(invoke)
  }

  /** Android 9's question was answered: publishes the export, or leaves it in the app's folder. */
  @PermissionCallback
  fun publishOnceAnswered(invoke: Invoke) {
    if (getPermissionState(STORAGE_PERMISSION) == PermissionState.GRANTED) {
      publish(invoke)
    } else {
      invoke.resolve(JSObject())
    }
  }

  private fun publish(invoke: Invoke) {
    val file = File(invoke.parseArgs(PublishVideoArgs::class.java).filePath)
    // An export can weigh hundreds of megabytes: copy it away from the interface's thread.
    Thread {
      try {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.Q) {
          moveIntoSharedFolder(file, invoke)
        } else {
          invoke.resolve(moveIntoGallery(file))
        }
      } catch (exception: Exception) {
        Logger.error("Kadr: the export could not be put in the gallery: ${exception.message}")
        invoke.reject(exception.message ?: "the export could not be put in the gallery")
      }
    }.start()
  }

  /** Opens the system's share sheet on the gallery's entry, or on a file of the app's folder. */
  @Command
  fun shareVideo(invoke: Invoke) {
    val args = invoke.parseArgs(ShareVideoArgs::class.java)
    try {
      val uri = args.galleryUri?.let { Uri.parse(it) }
        ?: args.filePath?.let { path ->
          FileProvider.getUriForFile(activity, "${activity.packageName}.fileprovider", File(path))
        }
        ?: throw IOException("there is no video to share")
      val kind = args.galleryUri?.let { kindOfGalleryAddress(it) }
        ?: args.filePath?.let { kindOfFile(File(it)) }
        ?: ExportKind.VIDEO
      val send = Intent(Intent.ACTION_SEND).apply {
        type = args.filePath?.let { kindOfFile(File(it)).mimeTypeOf(File(it)) } ?: kind.sharedType
        putExtra(Intent.EXTRA_STREAM, uri)
        // The chooser passes the read permission on through the clip data.
        clipData = ClipData.newRawUri("", uri)
        addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
      }
      activity.startActivity(Intent.createChooser(send, args.chooserTitle))
      invoke.resolve(JSObject())
    } catch (exception: Exception) {
      Logger.error("Kadr: the share sheet could not open: ${exception.message}")
      invoke.reject(exception.message ?: "the share sheet could not open")
    }
  }

  @RequiresApi(Build.VERSION_CODES.Q)
  private fun moveIntoGallery(file: File): JSObject {
    if (!file.isFile) {
      throw IOException("${file.absolutePath} does not exist")
    }
    val folder = galleryFolderOf(kindOfFile(file))
    val uri = try {
      copyIntoGallery(file, file.name, folder)
    } catch (refusal: NameRefusedException) {
      // The gallery numbers the exports of a same name, but only a few dozen.
      Logger.error("Kadr: the gallery refused the name ${file.name}: ${refusal.message}")
      copyIntoGallery(file, datedNameOf(file), folder)
    }
    // The gallery's copy is the export from now on.
    if (!file.delete()) {
      Logger.error("Kadr: ${file.absolutePath} stayed in the app's folder")
    }
    // The gallery renames a file whose name is taken ("Name (1).mp4").
    val name = activity.contentResolver
      .query(uri, arrayOf(MediaStore.MediaColumns.DISPLAY_NAME), null, null, null)
      ?.use { cursor -> if (cursor.moveToFirst()) cursor.getString(0) else null }
      ?: file.name
    return JSObject().apply {
      put("uri", uri.toString())
      put("folder", folder)
      put("name", name)
    }
  }

  /**
   * Copies `file` into a new entry of the gallery's `folder` called `name`, seen
   * by the other apps once it is whole, and answers the entry's address.
   */
  @RequiresApi(Build.VERSION_CODES.Q)
  private fun copyIntoGallery(file: File, name: String, folder: String): Uri {
    val resolver = activity.contentResolver
    val kind = kindOfFile(file)
    val pending = ContentValues().apply {
      put(MediaStore.MediaColumns.DISPLAY_NAME, name)
      put(MediaStore.MediaColumns.MIME_TYPE, kind.mimeTypeOf(file))
      put(MediaStore.MediaColumns.RELATIVE_PATH, folder)
      put(MediaStore.MediaColumns.IS_PENDING, 1)
    }
    val collection = when (kind) {
      ExportKind.SOUND -> MediaStore.Audio.Media.getContentUri(MediaStore.VOLUME_EXTERNAL_PRIMARY)
      ExportKind.PICTURE -> MediaStore.Images.Media.getContentUri(MediaStore.VOLUME_EXTERNAL_PRIMARY)
      ExportKind.VIDEO -> MediaStore.Video.Media.getContentUri(MediaStore.VOLUME_EXTERNAL_PRIMARY)
    }
    val uri = refusedForItsName { resolver.insert(collection, pending) }
      ?: throw NameRefusedException("the gallery refused a new file")
    try {
      val output = resolver.openOutputStream(uri)
        ?: throw IOException("the gallery's file could not be opened")
      output.use { target -> file.inputStream().use { source -> source.copyTo(target, COPY_BUFFER_SIZE) } }
      val published = ContentValues().apply { put(MediaStore.MediaColumns.IS_PENDING, 0) }
      refusedForItsName { resolver.update(uri, published, null, null) }
    } catch (exception: Exception) {
      // A half-written entry would show in the gallery as a broken file.
      resolver.delete(uri, null, null)
      throw exception
    }
    return uri
  }

  /**
   * Runs `write`, a change of the gallery's entries. It fails with one kind of
   * error or another, by the phone's version, when it finds no free name for the
   * file; a full storage fails while the file is copied instead.
   */
  private fun <Result> refusedForItsName(write: () -> Result): Result =
    try {
      write()
    } catch (exception: RuntimeException) {
      throw NameRefusedException(exception.message ?: exception.toString())
    }

  /** The gallery took no file of that name. */
  private class NameRefusedException(message: String) : IOException(message)

  /** The export's name with the date and time added, which no other export has. */
  private fun datedNameOf(file: File): String {
    val now = SimpleDateFormat("yyyy-MM-dd HH.mm.ss", Locale.ROOT).format(Date())
    return "${file.nameWithoutExtension} $now.${file.extension}"
  }

  /** Where the gallery keeps the exports of `kind`, as the phone's file apps show it. */
  private fun galleryFolderOf(kind: ExportKind) = "${kind.galleryDirectory}/$GALLERY_FOLDER"

  /**
   * Android 9: copies the export into the phone's shared folder, has the gallery
   * index it, then deletes the app's copy and answers with the gallery's address.
   */
  private fun moveIntoSharedFolder(file: File, invoke: Invoke) {
    if (!file.isFile) {
      throw IOException("${file.absolutePath} does not exist")
    }
    val kind = kindOfFile(file)
    @Suppress("DEPRECATION") // The way there on Android 9, which has no `RELATIVE_PATH`.
    val folder = File(Environment.getExternalStoragePublicDirectory(kind.galleryDirectory), GALLERY_FOLDER)
    if (!folder.isDirectory && !folder.mkdirs()) {
      throw IOException("${folder.absolutePath} could not be made")
    }
    val target = freeFileIn(folder, file)
    try {
      file.inputStream().use { source -> target.outputStream().use { source.copyTo(it, COPY_BUFFER_SIZE) } }
    } catch (exception: Exception) {
      target.delete()
      throw exception
    }
    MediaScannerConnection.scanFile(
      activity,
      arrayOf(target.absolutePath),
      arrayOf(kind.mimeTypeOf(file))
    ) { _, uri ->
      if (uri == null) {
        // Not in the gallery: the app's copy stays the export.
        target.delete()
        invoke.reject("the gallery refused ${target.name}")
      } else {
        if (!file.delete()) {
          Logger.error("Kadr: ${file.absolutePath} stayed in the app's folder")
        }
        invoke.resolve(JSObject().apply {
          put("uri", uri.toString())
          put("folder", galleryFolderOf(kind))
          put("name", target.name)
        })
      }
    }
  }

  /** `<name>.<extension>` in `folder`, or `<name> (1).<extension>` and so on when it is taken, as the gallery names files. */
  private fun freeFileIn(folder: File, file: File): File =
    generateSequence(0) { it + 1 }
      .map { number ->
        val suffix = if (number == 0) "" else " ($number)"
        File(folder, "${file.nameWithoutExtension}$suffix.${file.extension}")
      }
      .first { !it.exists() }

  /** What an export is, by its file's extension, and where the gallery keeps it. */
  private enum class ExportKind(val galleryDirectory: String, val sharedType: String) {
    VIDEO(Environment.DIRECTORY_MOVIES, "video/mp4"),
    SOUND(Environment.DIRECTORY_MUSIC, "audio/mpeg"),
    PICTURE(Environment.DIRECTORY_PICTURES, "image/*");

    /** The file's own type: a picture is a GIF, a PNG or a JPEG. */
    fun mimeTypeOf(file: File): String = when (this) {
      PICTURE -> when (file.extension.lowercase()) {
        "gif" -> "image/gif"
        "png" -> "image/png"
        else -> "image/jpeg"
      }
      else -> sharedType
    }
  }

  private fun kindOfFile(file: File): ExportKind = when (file.extension.lowercase()) {
    "mp3" -> ExportKind.SOUND
    "gif", "png", "jpg", "jpeg" -> ExportKind.PICTURE
    else -> ExportKind.VIDEO
  }

  private fun kindOfGalleryAddress(address: String): ExportKind = when {
    address.contains("/audio/") -> ExportKind.SOUND
    address.contains("/images/") -> ExportKind.PICTURE
    else -> ExportKind.VIDEO
  }

  companion object {
    /** The name of Android 9's storage permission in this plugin. */
    const val STORAGE_PERMISSION = "storage"
    private const val GALLERY_FOLDER = "Kadr"
    private const val COPY_BUFFER_SIZE = 1024 * 1024
  }
}
