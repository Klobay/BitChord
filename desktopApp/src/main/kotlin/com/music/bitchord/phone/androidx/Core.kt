@file:Suppress("PackageDirectoryMismatch")

package androidx.core.view

import com.music.bitchord.phone.android.view.View
import com.music.bitchord.phone.android.view.Window

/** A desktop window draws no status or navigation bar whose glyphs would need a colour. */
object WindowCompat {
    class Controller {
        var isAppearanceLightStatusBars = false
        var isAppearanceLightNavigationBars = false
    }

    @Suppress("UNUSED_PARAMETER")
    fun getInsetsController(window: Window, view: View) = Controller()
}
