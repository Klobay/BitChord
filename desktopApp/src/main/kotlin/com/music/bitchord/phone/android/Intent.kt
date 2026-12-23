@file:Suppress("PackageDirectoryMismatch")

package com.music.bitchord.phone.android.content

import com.music.bitchord.desktop.DesktopExternalLinks
import com.music.bitchord.desktop.DesktopPlayerHost
import com.music.bitchord.phone.android.net.Uri

/**
 * The two things the phone's screens start other apps for: opening a link, and sharing some text.
 * Windows has no share sheet an app like this can reach, so what would be shared is copied.
 */
class Intent(private val action: String, private val address: Uri? = null) {
    var type: String? = null
    private var text: String? = null

    fun putExtra(name: String, value: String?): Intent {
        if (name == EXTRA_TEXT) text = value
        return this
    }

    internal fun start() {
        when (action) {
            ACTION_VIEW -> address?.let { DesktopExternalLinks.open(it.toString()) }
            ACTION_SEND -> text?.let {
                DesktopExternalLinks.copy(it)
                DesktopPlayerHost.showMessage("Link copied")
            }
        }
    }

    companion object {
        const val ACTION_VIEW = "view"
        const val ACTION_SEND = "send"
        const val EXTRA_TEXT = "text"

        @Suppress("UNUSED_PARAMETER")
        fun createChooser(target: Intent, title: String?): Intent = target
    }
}
