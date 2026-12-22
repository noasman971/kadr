package org.kadr.mobile

import android.content.Context

/**
 * Remembers that a picker is open or that its files are being copied, until the
 * page has its answer: Android may end Kadr meanwhile, and the files chosen are
 * then lost. The page asks for it when it starts, to tell the user
 * (`take_lost_pick` in `media_picker.rs`).
 */
object PickMark {
  private const val STORE_NAME = "media-picker"
  private const val IS_AWAITED = "isPickAwaited"

  /** The pick the page now shown waits for (its call's number). */
  private var awaitedPick: Long? = null

  /** The picker opens for the call `pick`. */
  @Synchronized
  fun put(context: Context, pick: Long) {
    awaitedPick = pick
    storeOf(context).edit().putBoolean(IS_AWAITED, true).apply()
  }

  /** The page gets the answer of `pick`; nothing when another page asked for it. */
  @Synchronized
  fun clear(context: Context, pick: Long) {
    if (awaitedPick == pick) {
      awaitedPick = null
      storeOf(context).edit().remove(IS_AWAITED).apply()
    }
  }

  /** A new page is made: nobody hears the answers the last one waited for. */
  @Synchronized
  fun forgetPage() {
    awaitedPick = null
  }

  /** Whether files chosen for an earlier page never reached it; said once. */
  @Synchronized
  fun take(context: Context): Boolean {
    val isLost = storeOf(context).getBoolean(IS_AWAITED, false)
    awaitedPick = null
    storeOf(context).edit().remove(IS_AWAITED).apply()
    return isLost
  }

  private fun storeOf(context: Context) = context.getSharedPreferences(STORE_NAME, Context.MODE_PRIVATE)
}
