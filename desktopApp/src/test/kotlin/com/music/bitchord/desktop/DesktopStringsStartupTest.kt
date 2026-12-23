package com.music.bitchord.desktop

import java.util.Locale
import kotlin.test.Test
import kotlin.test.assertEquals

class DesktopStringsStartupTest {

    /** Loads the strings afresh, as the app does when it starts. */
    private class FreshLoader(parent: ClassLoader) : ClassLoader(parent) {
        override fun loadClass(name: String, resolve: Boolean): Class<*> {
            if (FRESH.none(name::startsWith)) return super.loadClass(name, resolve)
            findLoadedClass(name)?.let { return it }
            val bytes = parent.getResourceAsStream(name.replace('.', '/') + ".class")!!.use { it.readBytes() }
            return defineClass(name, bytes, 0, bytes.size)
        }
    }

    @Test
    fun `the system's language is in force from the start`() {
        val before = Locale.getDefault()
        val chosen = DesktopStrings.language.value
        DesktopStrings.setLanguage("")
        Locale.setDefault(Locale.GERMANY)
        try {
            val strings = FreshLoader(javaClass.classLoader).loadClass(DesktopStrings::class.java.name)
            val get = strings.getMethod("get", String::class.java, String::class.java)
            assertEquals("Bibliothek", get.invoke(strings.getField("INSTANCE").get(null), "library", ""))
        } finally {
            Locale.setDefault(before)
            DesktopStrings.setLanguage(chosen)
        }
    }

    private companion object {
        val FRESH = listOf("com.music.bitchord.desktop.DesktopStrings", "com.music.bitchord.phone.PhoneCatalogue")
    }
}
