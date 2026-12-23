package com.music.bitchord.desktop

import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.clickable
import androidx.compose.runtime.remember
import androidx.compose.runtime.Composable
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Modifier

/**
 * Whether the panels drawn here are pages of Settings rather than cards over the page. Provided by
 * the Settings host, so the same screen is a card from the player and a page from Settings.
 */
internal val LocalDesktopPanelIsPage = staticCompositionLocalOf { false }

/**
 * A row's tap. On a page the row does not light up under the pointer — only its switch, slider or
 * chip does; on a card it keeps the usual wash.
 */
@Composable
internal fun Modifier.desktopRowClickable(enabled: Boolean = true, onClick: () -> Unit): Modifier {
    val interaction = remember { MutableInteractionSource() }
    return if (LocalDesktopPanelIsPage.current) {
        clickable(interactionSource = interaction, indication = null, enabled = enabled, onClick = onClick)
    } else {
        clickable(enabled = enabled, onClick = onClick)
    }
}
