@file:Suppress("PackageDirectoryMismatch")

package com.music.bitchord.data.remote

import com.music.bitchord.data.model.Song
import com.music.bitchord.phone.android.content.Context

/** A file's own cover is already on its row here: the library scan reads it. */
object RemoteArtworkStore {
    @Suppress("UNUSED_PARAMETER")
    fun resolveArt(context: Context, song: Song): String? = song.thumbnailUrl
}
