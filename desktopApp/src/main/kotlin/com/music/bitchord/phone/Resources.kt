package com.music.bitchord.phone

import com.music.bitchord.desktop.DesktopStrings
import org.w3c.dom.Element
import javax.xml.parsers.DocumentBuilderFactory

/**
 * What the phone's UI looks up by `R` number, found by name in the resource files the Android app
 * ships, which the build copies in under `/phone`.
 *
 * The words themselves come through [DesktopStrings], so the app's language setting covers these
 * pages and the desktop's own alike.
 */
internal object PhoneResources {

    fun string(id: Int): String = DesktopStrings[name(id)]

    fun string(id: Int, vararg arguments: Any?): String {
        val text = string(id)
        return if (arguments.isEmpty()) text else runCatching { text.format(*arguments) }.getOrDefault(text)
    }

    /**
     * Android picks the form with ICU's rules for the language. The catalogues here only ever tell
     * one from many, bar the Slavic ones and Hebrew, whose rules are short enough to say.
     */
    fun plural(id: Int, quantity: Int, vararg arguments: Any?): String {
        val forms = DesktopStrings.plurals(name(id))
        val text = forms[category(DesktopStrings.resolvedTag(), quantity)] ?: forms["other"] ?: return ""
        return if (arguments.isEmpty()) text else runCatching { text.format(*arguments) }.getOrDefault(text)
    }

    internal fun category(tag: String, n: Int): String = when (tag.substringBefore('-')) {
        "ja", "ko", "zh", "th", "vi", "id" -> "other"
        "fr", "hi", "fa" -> if (n == 0 || n == 1) "one" else "other"
        "ru" -> when {
            n % 10 == 1 && n % 100 != 11 -> "one"
            n % 10 in 2..4 && n % 100 !in 12..14 -> "few"
            else -> "many"
        }
        "pl" -> when {
            n == 1 -> "one"
            n % 10 in 2..4 && n % 100 !in 12..14 -> "few"
            else -> "many"
        }
        "he" -> when (n) {
            1 -> "one"
            2 -> "two"
            else -> "other"
        }
        else -> if (n == 1) "one" else "other"
    }

    fun drawable(id: Int): ByteArray = bytes("drawable/${name(id)}.xml")

    fun font(id: Int): ByteArray {
        val name = name(id)
        return read("font/$name.otf") ?: bytes("font/$name.ttf")
    }

    private fun bytes(path: String): ByteArray = read(path) ?: error("missing phone resource $path")

    private fun read(path: String): ByteArray? =
        PhoneResources::class.java.getResourceAsStream("/phone/$path")?.use { it.readBytes() }

    /** The numbering `generatePhoneResources` gives: the type in the high half, its place in the low. */
    internal fun name(id: Int): String {
        val names = when (id shr 16) {
            1 -> ResourceNames.string
            2 -> ResourceNames.plurals
            3 -> ResourceNames.drawable
            else -> ResourceNames.font
        }
        return names[id and 0xFFFF]
    }
}

/** An Android catalogue: its strings, and its plurals by name and then quantity. */
internal class PhoneCatalogue(val strings: Map<String, String>, val plurals: Map<String, Map<String, String>>) {
    companion object {
        val Empty = PhoneCatalogue(emptyMap(), emptyMap())

        /** [directory] as Android names it — `values`, `values-de`, `values-b+zh+Hant`. */
        fun load(directory: String): PhoneCatalogue = runCatching {
            val stream = PhoneCatalogue::class.java.getResourceAsStream("/phone/$directory/strings.xml")
                ?: return@runCatching Empty
            val document = stream.use { DocumentBuilderFactory.newInstance().newDocumentBuilder().parse(it) }
            val strings = document.getElementsByTagName("string")
            val plurals = document.getElementsByTagName("plurals")
            PhoneCatalogue(
                strings = buildMap {
                    for (index in 0 until strings.length) {
                        val node = strings.item(index) as Element
                        put(node.getAttribute("name").replace('.', '_'), DesktopStrings.unescape(node.textContent))
                    }
                },
                plurals = buildMap {
                    for (index in 0 until plurals.length) {
                        val node = plurals.item(index) as Element
                        val items = node.getElementsByTagName("item")
                        put(
                            node.getAttribute("name").replace('.', '_'),
                            buildMap {
                                for (item in 0 until items.length) {
                                    val form = items.item(item) as Element
                                    put(form.getAttribute("quantity"), DesktopStrings.unescape(form.textContent))
                                }
                            },
                        )
                    }
                },
            )
        }.getOrDefault(Empty)
    }
}
