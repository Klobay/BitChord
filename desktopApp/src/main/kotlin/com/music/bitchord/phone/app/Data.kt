@file:Suppress("PackageDirectoryMismatch")

package com.music.bitchord.data

/** The one question the phone's pages ask about playlists kept on the device. */
object OfflinePlaylists {
    const val PREFIX = "local:offline:"
    const val LIKED_ID = "liked"

    fun isLikedPage(browseId: String?): Boolean = browseId == PREFIX + LIKED_ID
}
