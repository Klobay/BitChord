@file:Suppress("PackageDirectoryMismatch")

package com.music.bitchord.data.webdav

import com.music.bitchord.data.model.Song
import com.music.bitchord.phone.android.content.Context
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow

/** The desktop has no WebDAV library to upload to, so nothing is ever uploadable. */
object WebDavUploads {
    sealed interface TrackState {
        data class Running(val fraction: Float) : TrackState
        data class Failed(val reason: String) : TrackState
    }

    val active: StateFlow<Map<String, TrackState>> = MutableStateFlow(emptyMap())

    @Suppress("UNUSED_PARAMETER")
    fun isUploadable(song: Song): Boolean = false

    @Suppress("UNUSED_PARAMETER")
    fun upload(context: Context, song: Song) = Unit
}
