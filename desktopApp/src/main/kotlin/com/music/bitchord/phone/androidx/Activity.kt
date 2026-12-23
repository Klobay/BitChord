@file:Suppress("PackageDirectoryMismatch")

package androidx.activity.compose

import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState

/** Android's back, answered by Escape, Alt+Left and the mouse's back button. */
@Composable
fun BackHandler(enabled: Boolean = true, onBack: () -> Unit) = BackLayer(BackLayers.pages, enabled, onBack)

/** The same for an alert, which is above everything: pages, menus and the player. */
@Composable
fun AlertBackHandler(onDismiss: () -> Unit) = BackLayer(BackLayers.alerts, enabled = true, onDismiss)

@Composable
private fun BackLayer(layers: BackLayers, enabled: Boolean, onBack: () -> Unit) {
    val current by rememberUpdatedState(onBack)
    DisposableEffect(layers, enabled) {
        val layer = { current() }
        if (enabled) layers.push(layer)
        onDispose { layers.remove(layer) }
    }
}

/** What back would close, the newest last. Only the UI thread touches it. */
class BackLayers {
    private val open = ArrayList<() -> Unit>()

    fun push(layer: () -> Unit) {
        open += layer
    }

    fun remove(layer: () -> Unit) {
        open -= layer
    }

    /** Closes the newest. False when there was nothing to close. */
    fun dispatch(): Boolean {
        val top = open.lastOrNull() ?: return false
        top()
        return true
    }

    companion object {
        /** Layers a page opened over itself: the search in an album, a selection of folders. */
        val pages = BackLayers()
        val alerts = BackLayers()
    }
}
