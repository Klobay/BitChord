@file:Suppress("PackageDirectoryMismatch")

package com.music.bitchord.phone.android.net

import java.net.URLEncoder

/** A file's address, as the phone's download code hands it to the UI. */
@JvmInline
value class Uri(private val value: String) {
    override fun toString(): String = value

    companion object {
        fun parse(address: String): Uri = Uri(address)

        /** Android's percent-encoding, which writes a space as `%20` where a form writes `+`. */
        fun encode(text: String): String = URLEncoder.encode(text, Charsets.UTF_8).replace("+", "%20")
    }
}
