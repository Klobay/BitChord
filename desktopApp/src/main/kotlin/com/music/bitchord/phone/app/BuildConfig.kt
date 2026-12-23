@file:Suppress("PackageDirectoryMismatch")

package com.music.bitchord

/** What the phone's code reads of its generated `BuildConfig`. */
object BuildConfig {
    val VERSION_NAME: String = System.getProperty("bitchord.version") ?: "dev"
}
