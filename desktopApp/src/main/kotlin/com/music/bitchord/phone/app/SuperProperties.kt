@file:Suppress("PackageDirectoryMismatch")

package com.music.bitchord.data.discord

import com.music.bitchord.desktop.DesktopDiscordRpc

object SuperProperties {
    val userAgent: String get() = DesktopDiscordRpc.USER_AGENT
    val superPropertiesBase64: String get() = DesktopDiscordRpc.superProperties()
}
