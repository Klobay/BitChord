@file:Suppress("PackageDirectoryMismatch")

package com.music.bitchord.playback

/** The desktop plays a music video's sound under its artwork; it has no picture to show. */
object MusicOnlyPlayback {
    @Suppress("UNUSED_PARAMETER")
    fun showsPicture(videoId: String): Boolean = false
}
