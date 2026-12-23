package com.music.bitchord.desktop

import com.music.bitchord.phone.PhoneCatalogue
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import java.util.Locale
import javax.xml.parsers.DocumentBuilderFactory

/**
 * The app's own copy, in whichever language is in force.
 *
 * The catalogues are Android's own, copied in at build time from its `res` values folders,
 * so a translation written once is read by both targets and desktop never drifts into its own
 * wording for a string Android already has.
 *
 * A key with no translation in the chosen language falls back to English rather than showing the
 * key: a half-translated locale should read as mostly-English, not as a debug build.
 */
object DesktopStrings {

    /** The languages there are catalogues for, by IETF tag. */
    val available: List<DesktopLanguage> = listOf(
        DesktopLanguage("", "System default"),
        DesktopLanguage("en", "English"),
        DesktopLanguage("de", "Deutsch"),
        DesktopLanguage("es", "Español"),
        DesktopLanguage("fa", "فارسی"),
        DesktopLanguage("fr", "Français"),
        DesktopLanguage("he", "עברית"),
        DesktopLanguage("hi", "हिन्दी"),
        DesktopLanguage("id", "Bahasa Indonesia"),
        DesktopLanguage("it", "Italiano"),
        DesktopLanguage("ja", "日本語"),
        DesktopLanguage("ko", "한국어"),
        DesktopLanguage("pl", "Polski"),
        DesktopLanguage("pt", "Português"),
        DesktopLanguage("ru", "Русский"),
        DesktopLanguage("sv", "Svenska"),
        DesktopLanguage("th", "ไทย"),
        DesktopLanguage("tr", "Türkçe"),
        DesktopLanguage("vi", "Tiếng Việt"),
        DesktopLanguage("zh-Hans", "简体中文"),
        DesktopLanguage("zh-Hant", "繁體中文"),
    )

    private val english: PhoneCatalogue by lazy { catalogue("en") }

    @Volatile
    private var current: PhoneCatalogue = PhoneCatalogue.Empty

    private val _language = MutableStateFlow(DesktopPersistence().string(KEY_LANGUAGE))

    /** The stored choice: a tag, or blank for the system's own language. */
    val language: StateFlow<String> = _language

    init {
        current = catalogue(resolvedTag())
    }

    /** Which catalogue is actually in use, after the system default is resolved. */
    fun resolvedTag(): String {
        val chosen = _language.value
        // Migrate legacy single "zh" (Simplified) to explicit script tag.
        if (chosen.isNotBlank()) {
            if (chosen == "zh") return "zh-Hans"
            if (available.any { it.tag.equals(chosen, ignoreCase = true) }) return chosen
            return com.music.bitchord.data.LocaleTags.normalizeAppTag(chosen)
        }
        val system = com.music.bitchord.data.LocaleTags.normalizeAppTag(
            Locale.getDefault().toLanguageTag(),
        )
        return if (available.any { it.tag.equals(system, ignoreCase = true) }) system else "en"
    }

    /**
     * One language, all its layers.
     *
     * The phone's own catalogue does most of the work. `desktop-<tag>.xml` holds the copy only
     * this target has — its window chrome, the source editor, output precision — and is laid over
     * the top, so a desktop key never collides with an Android one.
     */
    private fun catalogue(tag: String): PhoneCatalogue {
        val phone = PhoneCatalogue.load(phoneDirectory(tag))
        return PhoneCatalogue(strings = phone.strings + load("desktop-$tag"), plurals = phone.plurals)
    }

    /** Where Android keeps [tag], which for some is not under the tag itself. */
    internal fun phoneDirectory(tag: String): String = when (tag) {
        "en" -> "values"
        "zh-Hans" -> "values-zh"
        "zh-Hant" -> "values-b+zh+Hant"
        else -> "values-$tag"
    }

    fun setLanguage(tag: String) {
        DesktopPersistence().saveString(KEY_LANGUAGE, tag)
        _language.value = tag
        current = catalogue(resolvedTag())
    }

    /** The label shown for the stored choice. */
    fun languageLabel(): String =
        available.firstOrNull { it.tag == _language.value }?.label ?: "System default"

    /**
     * The string for [key], or [fallback] when no catalogue has one.
     *
     * The fallback is the English text the call site would otherwise have held literally, so an
     * untranslated key still reads as the sentence it was written as.
     */
    operator fun get(key: String, fallback: String = key): String =
        current.strings[key] ?: english.strings[key] ?: fallback

    /** Every form of the plural [key], by the quantity Android names it for. */
    internal fun plurals(key: String): Map<String, String> =
        current.plurals[key] ?: english.plurals[key].orEmpty()

    /** As [get], with Android's `%1$s`-style positional arguments filled in. */
    fun format(key: String, vararg arguments: Any?, fallback: String = key): String =
        runCatching { String.format(get(key, fallback), *arguments) }.getOrDefault(get(key, fallback))

    private fun load(tag: String): Map<String, String> = runCatching {
        val stream = DesktopStrings::class.java.getResourceAsStream("/strings/$tag.xml")
            ?: return@runCatching emptyMap()
        val document = stream.use {
            DocumentBuilderFactory.newInstance()
                .apply { isNamespaceAware = false }
                .newDocumentBuilder()
                .parse(it)
        }
        val nodes = document.getElementsByTagName("string")
        buildMap {
            for (index in 0 until nodes.length) {
                val node = nodes.item(index)
                val name = node.attributes?.getNamedItem("name")?.nodeValue ?: continue
                put(name, unescape(node.textContent.orEmpty()))
            }
        }
    }.getOrDefault(emptyMap())

    /**
     * A catalogue value as the UI should read it.
     *
     * Android escapes an apostrophe for its own resource parser, and a `\uXXXX` can survive a
     * round trip out of source into a catalogue — either of which would otherwise be drawn
     * literally, which is how "Don't" once reached the screen as "Don\u2019t".
     */
    internal fun unescape(raw: String): String {
        val decoded = UNICODE_ESCAPE.replace(raw) { it.groupValues[1].toInt(16).toChar().toString() }
        return decoded.replace("\\'", "'").replace("\\\"", "\"").replace("\\n", "\n")
    }

    internal const val KEY_LANGUAGE = "app_language"
}

/** One entry in the language picker. */
data class DesktopLanguage(val tag: String, val label: String)

/** Outside the object, whose catalogues are read, and need this, while it is still being set up. */
private val UNICODE_ESCAPE = Regex("""\\u([0-9a-fA-F]{4})""")
