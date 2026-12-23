@file:Suppress("PackageDirectoryMismatch")

package com.music.bitchord.phone.android.text.format

import java.time.Instant
import java.time.ZoneId
import java.time.format.DateTimeFormatter

object DateFormat {
    fun format(pattern: String, atMs: Long): CharSequence =
        DateTimeFormatter.ofPattern(pattern).withZone(ZoneId.systemDefault()).format(Instant.ofEpochMilli(atMs))
}
