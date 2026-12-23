@file:Suppress("PackageDirectoryMismatch")

package com.music.bitchord.ui.player

import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier

/** Never reached — see [com.music.bitchord.playback.MusicOnlyPlayback]. */
@Suppress("UNUSED_PARAMETER")
@Composable
internal fun AndroidMusicVideo(
    videoId: String,
    fit: Boolean,
    onRenderedChanged: (Boolean) -> Unit,
    modifier: Modifier,
    priority: Int = 1,
) = Unit
