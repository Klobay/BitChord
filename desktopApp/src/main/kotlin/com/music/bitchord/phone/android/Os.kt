@file:Suppress("PackageDirectoryMismatch")

package com.music.bitchord.phone.android.os

/** Every effect the phone switches on by Android version exists in Skia, so this is a recent one. */
object Build {
    object VERSION {
        const val SDK_INT = 35
    }

    object VERSION_CODES {
        const val R = 30
        const val S = 31
        const val TIRAMISU = 33
        const val UPSIDE_DOWN_CAKE = 34
    }
}
