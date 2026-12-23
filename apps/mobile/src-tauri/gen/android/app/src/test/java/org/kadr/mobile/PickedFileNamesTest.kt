package org.kadr.mobile

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/** The names and the photo sizes the picker's copies get. */
class PickedFileNamesTest {
  @Test
  fun aNameKeepsItsAccentsAndItsAlphabet() {
    assertEquals("Été à Paris.mp4", PickedFileNames.safe("Été à Paris.mp4"))
    assertEquals("夏の思い出 🎉.mov", PickedFileNames.safe("夏の思い出 🎉.mov"))
    assertEquals("Mr. Blue Sky", PickedFileNames.safe("Mr. Blue Sky"))
  }

  @Test
  fun whatFileSystemsRefuseIsReplaced() {
    assertEquals("a_b_c_d_e_f_g_h_i.mp4", PickedFileNames.safe("a/b\\c:d*e?f\"g<h>i.mp4"))
    assertEquals("one_two.srt", PickedFileNames.safe("one\ntwo.srt"))
    // Never hidden, never another folder.
    assertEquals("_secret.mp4", PickedFileNames.safe("../secret.mp4"))
    assertEquals("", PickedFileNames.safe(" .. "))
  }

  @Test
  fun aLongNameKeepsItsExtensionAndItsWholeLetters() {
    for (letter in listOf("a", "é", "夏", "🎉")) {
      val name = PickedFileNames.safe("${letter.repeat(300)}.mp4")
      assertTrue(name, name.endsWith("$letter.mp4"))
      assertTrue(name, name.toByteArray().size <= 204)
    }
  }

  @Test
  fun anExtensionIsShortAndMadeOfLettersAndDigits() {
    assertEquals("MP4", PickedFileNames.extensionOf("VID.1.MP4"))
    assertEquals("", PickedFileNames.extensionOf("Mr. Blue Sky"))
    assertEquals("", PickedFileNames.extensionOf("no extension"))
    assertEquals("VID.1", PickedFileNames.stemOf("VID.1.MP4"))
    assertEquals("Mr. Blue Sky", PickedFileNames.stemOf("Mr. Blue Sky"))
  }

  @Test
  fun aPhotoIsShrunkOnlyWhenItIsTooLarge() {
    for ((width, height) in listOf(4000 to 3000, 4320 to 3240, 1080 to 8000, 8192 to 1500, 0 to 0)) {
      assertEquals("$width x $height", 1.0, PhotoSizes.scaleOf(width, height), 0.0)
    }
    // 50 million pixels, on its side or not: as many as 4320 x 3240.
    for ((width, height) in listOf(8160 to 6120, 6120 to 8160)) {
      val scale = PhotoSizes.scaleOf(width, height)
      assertEquals(4320, PhotoSizes.scaled(maxOf(width, height), scale), 1)
      assertEquals(3240, PhotoSizes.scaled(minOf(width, height), scale), 1)
    }
    // A panorama: its longest side is what a phone's GPU takes.
    assertEquals(8192, PhotoSizes.scaled(16000, PhotoSizes.scaleOf(16000, 1000)), 1)
    assertEquals(1, PhotoSizes.scaled(1, 0.1))
  }

  private fun assertEquals(expected: Int, actual: Int, tolerance: Int) =
    assertTrue("$actual instead of $expected", kotlin.math.abs(expected - actual) <= tolerance)
}
