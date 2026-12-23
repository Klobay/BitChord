@file:Suppress("PackageDirectoryMismatch")

package com.music.bitchord.playback

import com.music.bitchord.desktop.DesktopSleepTimer
import kotlinx.coroutines.flow.StateFlow
import kotlin.math.roundToInt

/** The phone's sleep timer, run by [DesktopSleepTimer]. */
object SleepTimer {
    val deadline: StateFlow<Long?> get() = DesktopSleepTimer.deadline
    val minutes: StateFlow<Int?> get() = DesktopSleepTimer.minutes
    val afterTrack: StateFlow<Boolean> get() = DesktopSleepTimer.afterTrack

    val PRESETS get() = DesktopSleepTimer.presets
    const val STEP_MINUTES = 5
    const val MAX_MINUTES = 720

    fun minutesAt(fraction: Float): Int {
        val raw = STEP_MINUTES + fraction.coerceIn(0f, 1f) * (MAX_MINUTES - STEP_MINUTES)
        return (raw / STEP_MINUTES).roundToInt() * STEP_MINUTES
    }

    fun fractionOf(minutes: Int): Float =
        (minutes - STEP_MINUTES).toFloat() / (MAX_MINUTES - STEP_MINUTES)

    fun start(minutes: Int) = DesktopSleepTimer.start(minutes)
    fun startAfterTrack() = DesktopSleepTimer.startAfterTrack()
    fun cancel() = DesktopSleepTimer.cancel()
    fun remainingMs(): Long? = DesktopSleepTimer.remainingMs()
}
