@file:Suppress("PackageDirectoryMismatch")

package com.music.bitchord.phone.android.util

import com.music.bitchord.desktop.DesktopTrackLog

/** Logcat, into the app's own log file. Only what went wrong is kept. */
object Log {
    @Suppress("UNUSED_PARAMETER")
    fun d(tag: String, message: String): Int = 0

    @Suppress("UNUSED_PARAMETER")
    fun i(tag: String, message: String): Int = 0

    fun w(tag: String, message: String, cause: Throwable? = null): Int {
        DesktopTrackLog.log("$tag: $message${cause?.let { " — ${it.message}" }.orEmpty()}")
        return 0
    }

    fun e(tag: String, message: String, cause: Throwable? = null): Int = w(tag, message, cause)
}
