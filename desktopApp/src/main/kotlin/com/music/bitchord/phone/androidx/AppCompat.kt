@file:Suppress("PackageDirectoryMismatch")

package androidx.appcompat.app

import com.music.bitchord.desktop.DesktopStrings
import java.util.Locale

/** The language the app is set to, which here is [DesktopStrings]' business. */
object AppCompatDelegate {
    fun getApplicationLocales(): Locales = Locales

    object Locales {
        @Suppress("UNUSED_PARAMETER")
        fun get(index: Int): Locale? = Locale.forLanguageTag(DesktopStrings.resolvedTag())
    }
}
