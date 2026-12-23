@file:Suppress("PackageDirectoryMismatch")

package androidx.compose.ui.window

import com.music.bitchord.phone.android.view.Window

/** Dialogs here are layers of the one window rather than windows of their own. */
interface DialogWindowProvider {
    val window: Window
}
