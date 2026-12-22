package org.kadr.mobile

/**
 * The names the copies of the chosen files get, and the size photos are kept
 * at: the plugin's arithmetic (`MediaPickerPlugin.kt`), away from the phone's
 * own classes.
 */
object PickedFileNames {
  /** What a copy still being written adds to its name (`app_folders.rs` clears those a killed app left). */
  const val UNFINISHED_SUFFIX = ".part"

  /** What no file name may hold on Android's shared storage or on Windows, as in `app_folders.rs`. */
  private val REFUSED_CHARACTERS = Regex("[/\\\\:*?\"<>|\\p{Cntrl}]")

  /**
   * The longest name without its extension, in bytes: a file name takes 255,
   * and the project, its exports and a copy being written add their own endings.
   */
  private const val LONGEST_STEM_IN_BYTES = 200

  /** The longest ending taken for an extension; "Mr. Blue Sky" has none. */
  private const val LONGEST_EXTENSION = 8

  /** `name` with only what file systems refuse replaced: accents and every alphabet stay. */
  fun safe(name: String): String {
    val allowed = name.replace(REFUSED_CHARACTERS, "_").trim().trimStart('.', ' ')
    val extension = extensionOf(allowed)
    val stem = (if (extension.isEmpty()) allowed else allowed.dropLast(extension.length + 1)).trim()
    return if (extension.isEmpty()) shortened(stem) else "${shortened(stem)}.$extension"
  }

  /** The extension at the end of `name`, without its dot; empty when it has none. */
  fun extensionOf(name: String): String {
    val extension = name.substringAfterLast('.', "")
    val isExtension = extension.length in 1..LONGEST_EXTENSION && extension.all { it.isLetterOrDigit() }
    return if (isExtension) extension else ""
  }

  /** `name` without its extension. */
  fun stemOf(name: String): String {
    val extension = extensionOf(name)
    return if (extension.isEmpty()) name else name.dropLast(extension.length + 1)
  }

  /** The start of `stem` that fits, never cutting a letter in two. */
  private fun shortened(stem: String): String {
    var bytes = 0
    var end = 0
    while (end < stem.length) {
      val letter = stem.codePointAt(end)
      bytes += String(Character.toChars(letter)).toByteArray(Charsets.UTF_8).size
      if (bytes > LONGEST_STEM_IN_BYTES) {
        return stem.substring(0, end).trim()
      }
      end += Character.charCount(letter)
    }
    return stem
  }
}

/** The size photos are kept at: enough for a 4K frame, and what a phone's GPU and memory hold. */
object PhotoSizes {
  /** The most pixels a photo keeps: a 4:3 photo of 4320 × 3240, twice a 4K frame's height across. */
  private const val MOST_PIXELS = 4320.0 * 3240.0

  /** The longest side a photo keeps (a panorama, a long screenshot): the largest picture every phone's GPU takes. */
  private const val LONGEST_SIDE = 8192.0

  /** What a photo of `width` × `height` pixels is multiplied by to be kept; 1 when it is as it is. */
  fun scaleOf(width: Int, height: Int): Double {
    if (width <= 0 || height <= 0) {
      return 1.0
    }
    val byPixels = Math.sqrt(MOST_PIXELS / (width.toDouble() * height.toDouble()))
    val bySide = LONGEST_SIDE / maxOf(width, height)
    return minOf(1.0, byPixels, bySide)
  }

  /** `side` pixels once multiplied by `scale`. */
  fun scaled(side: Int, scale: Double): Int = (side * scale).toInt().coerceAtLeast(1)
}
