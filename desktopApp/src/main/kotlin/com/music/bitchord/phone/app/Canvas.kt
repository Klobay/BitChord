@file:Suppress("PackageDirectoryMismatch")

package com.music.bitchord.data.canvas

import com.music.bitchord.desktop.DesktopCanvasClient
import com.music.bitchord.desktop.toShared
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

object CanvasRepository {
    suspend fun canvasForAlbum(album: String, artist: String): CanvasArtwork? =
        withContext(Dispatchers.IO) { DesktopCanvasClient.lookupAlbum(album, artist) }?.toShared()
}

/**
 * The phone inks a scanned signature white as it loads one. Coil transforms images on Android alone,
 * and signatures come from an address this app has no field for, so there is nothing to ink.
 */
object SignatureInkTransformation
