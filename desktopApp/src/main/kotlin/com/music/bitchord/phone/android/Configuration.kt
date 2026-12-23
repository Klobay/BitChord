@file:Suppress("PackageDirectoryMismatch")

package com.music.bitchord.phone.android.content.res

import com.music.bitchord.desktop.DesktopStrings
import java.util.Locale

class Configuration {
    /** Only ever used as an upper bound on a dialog's height. */
    val screenHeightDp: Int get() = 720

    val locales: LocaleList get() = LocaleList

    object LocaleList {
        @Suppress("UNUSED_PARAMETER")
        operator fun get(index: Int): Locale? = Locale.forLanguageTag(DesktopStrings.resolvedTag())
    }
}
