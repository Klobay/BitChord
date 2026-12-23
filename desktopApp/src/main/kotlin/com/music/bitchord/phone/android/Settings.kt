@file:Suppress("PackageDirectoryMismatch")

package com.music.bitchord.phone.android.provider

import com.music.bitchord.phone.android.content.ContentResolver

object Settings {
    object Global {
        const val ANIMATOR_DURATION_SCALE = "animator_duration_scale"

        /** Windows has no system-wide speed for animations, only the app's own Reduce animation. */
        @Suppress("UNUSED_PARAMETER")
        fun getFloat(resolver: ContentResolver, name: String, default: Float): Float = default
    }
}
