package com.music.bitchord.desktop

import coil3.ImageLoader
import coil3.SingletonImageLoader
import coil3.memory.MemoryCache
import coil3.request.crossfade

/** How the app's pictures are loaded: faded in as they arrive, and not hoarded. */
internal object DesktopImages {
    fun install() = SingletonImageLoader.setSafe { context ->
        ImageLoader.Builder(context)
            .crossfade(FADE_MS)
            // Covers are decoded at the size they are drawn, so this is a few hundred of them. Coil
            // takes a share of the heap when not told, though the pictures lie outside of it.
            .memoryCache { MemoryCache.Builder().maxSizeBytes(CACHE_BYTES).build() }
            .build()
    }

    /** Lets go of the pictures nothing is showing. */
    fun trim() {
        SingletonImageLoader.get(coil3.PlatformContext.INSTANCE).memoryCache?.clear()
    }

    private const val FADE_MS = 180
    private const val CACHE_BYTES = 40L * 1024 * 1024
}
