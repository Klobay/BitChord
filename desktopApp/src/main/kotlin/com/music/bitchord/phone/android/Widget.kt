@file:Suppress("PackageDirectoryMismatch")

package com.music.bitchord.phone.android.widget

import com.music.bitchord.desktop.DesktopPlayerHost
import com.music.bitchord.phone.android.content.Context

/** Android's passing message, shown in the app's own notice pill. */
class Toast private constructor(private val text: String) {
    fun show() = DesktopPlayerHost.showMessage(text)

    companion object {
        const val LENGTH_SHORT = 0
        const val LENGTH_LONG = 1

        @Suppress("UNUSED_PARAMETER")
        fun makeText(context: Context, text: String, duration: Int) = Toast(text)
    }
}
