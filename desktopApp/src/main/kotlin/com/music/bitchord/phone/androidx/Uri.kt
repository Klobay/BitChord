@file:Suppress("PackageDirectoryMismatch")

package androidx.core.net

import com.music.bitchord.phone.android.net.Uri

fun String.toUri(): Uri = Uri.parse(this)
