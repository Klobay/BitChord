@file:Suppress("PackageDirectoryMismatch")

package com.music.bitchord.data.sources

/** Android forbids plain http outside the local network; nothing on a computer does. */
@Suppress("UNUSED_PARAMETER")
internal fun cleartextPermitted(url: String): Boolean = true
