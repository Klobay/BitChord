@file:Suppress("PackageDirectoryMismatch")

package com.music.bitchord.data.discord

import com.music.bitchord.data.model.Song
import com.music.bitchord.desktop.DesktopDiscordRpc
import com.music.bitchord.desktop.DesktopDiscordSettings

/** What the phone's Discord page previews of the card; [DesktopDiscordRpc] is what sends one. */
object DiscordRPC {
    const val PROJECT_URL = DesktopDiscordRpc.PROJECT_URL
    const val DEFAULT_BUTTON_1 = DesktopDiscordSettings.DEFAULT_BUTTON_1
    const val DEFAULT_BUTTON_2 = DesktopDiscordSettings.DEFAULT_BUTTON_2

    fun watchUrl(song: Song): String = "https://music.youtube.com/watch?v=${song.videoId}"

    fun buttonLabel(text: String, fallback: String, song: Song): String =
        DesktopDiscordSettings.resolveVariables(text.ifEmpty { fallback }, song.title, song.artist, song.albumName)
            .trim().ifEmpty { fallback }
}
