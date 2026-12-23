@file:Suppress("PackageDirectoryMismatch")

package com.music.bitchord.phone.android.content

import com.music.bitchord.phone.PhoneResources
import com.music.bitchord.phone.android.content.res.Configuration
import java.io.File

/** As much of Android's `Context` as the phone's code asks for: its words, and somewhere to keep files. */
object Context {
    fun startActivity(intent: Intent) = intent.start()

    val applicationContext: Context get() = this

    /** Beside the analysis runtime's files — see `DesktopAnalysisRuntime`. */
    val filesDir: File by lazy {
        val base = System.getenv("XDG_DATA_HOME")?.takeIf(String::isNotBlank)
            ?: "${System.getProperty("user.home")}/.local/share"
        File(base, "bitchord").apply { mkdirs() }
    }
    val resources: Context get() = this
    val contentResolver: ContentResolver = ContentResolver

    val configuration: Configuration get() = Configuration()

    fun getString(id: Int): String = PhoneResources.string(id)
    fun getString(id: Int, vararg arguments: Any?): String = PhoneResources.string(id, *arguments)
    fun getQuantityString(id: Int, quantity: Int, vararg arguments: Any?): String =
        PhoneResources.plural(id, quantity, *arguments)
}

object ContentResolver
