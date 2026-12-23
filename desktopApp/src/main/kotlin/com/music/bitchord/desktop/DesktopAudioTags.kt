package com.music.bitchord.desktop

import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json
import org.bytedeco.ffmpeg.avformat.AVFormatContext
import org.bytedeco.ffmpeg.avformat.AVInputFormat
import org.bytedeco.ffmpeg.avutil.AVDictionary
import org.bytedeco.ffmpeg.global.avformat.AV_DISPOSITION_ATTACHED_PIC
import org.bytedeco.ffmpeg.global.avformat.avformat_close_input
import org.bytedeco.ffmpeg.global.avformat.avformat_find_stream_info
import org.bytedeco.ffmpeg.global.avformat.avformat_open_input
import org.bytedeco.ffmpeg.global.avutil.av_dict_get
import org.bytedeco.javacpp.BytePointer
import java.nio.file.Files
import java.nio.file.Path
import java.security.MessageDigest
import java.util.concurrent.ConcurrentHashMap

/**
 * What a music file says about itself: its title, artist, album, length and cover.
 *
 * Android has MediaStore, which reads all of that once and answers from its own database. This is
 * the same thing for a folder on a computer: read with the FFmpeg the player already carries, and
 * kept until the file changes, so a scan of a large library opens only what is new in it.
 */
internal object DesktopAudioTags {

    @Serializable
    data class Tags(
        val title: String? = null,
        val artist: String? = null,
        val album: String? = null,
        val seconds: Int? = null,
        /** The cover's file name in [covers], which songs of one album share. */
        val cover: String? = null,
    ) {
        val coverUrl: String? get() = cover?.let { covers.resolve(it).toUri().toString() }
    }

    private val root: Path by lazy { DesktopMediaCache.directory.resolveSibling("library") }
    private val covers: Path by lazy { root.resolve("covers").also { runCatching { Files.createDirectories(it) } } }
    private val index: Path get() = root.resolve("tags.json")
    private val json = Json { ignoreUnknownKeys = true }

    /** By path, size and date, so an edited file is a different entry. */
    private val known: ConcurrentHashMap<String, Tags> by lazy {
        ConcurrentHashMap(
            runCatching { json.decodeFromString<Map<String, Tags>>(Files.readString(index)) }.getOrDefault(emptyMap()),
        )
    }

    @Volatile
    private var changed = false

    /** The tags in [path]; empty when it has none or cannot be read. */
    fun read(path: Path): Tags {
        val key = runCatching { "$path|${Files.size(path)}|${Files.getLastModifiedTime(path).toMillis()}" }
            .getOrElse { return Tags() }
        known[key]?.takeIf { it.cover == null || Files.exists(covers.resolve(it.cover)) }?.let { return it }
        val tags = runCatching { probe(path) }
            .onFailure { DesktopTrackLog.log("library: could not read ${path.fileName}: ${it.message}") }
            .getOrDefault(Tags())
        known[key] = tags
        changed = true
        return tags
    }

    /** Keeps what a scan learned, and forgets files that are no longer there. */
    fun save(present: Set<Path>) {
        if (!changed) return
        changed = false
        val paths = present.mapTo(HashSet(), Path::toString)
        known.keys.removeIf { it.substringBeforeLast('|').substringBeforeLast('|') !in paths }
        runCatching {
            Files.createDirectories(root)
            Files.writeString(index, json.encodeToString(known.toMap()))
        }
    }

    private fun probe(path: Path): Tags {
        val context = AVFormatContext(null)
        // The plain path: FFmpeg does not percent-decode what it is given.
        val opened = avformat_open_input(context, path.toString(), null as AVInputFormat?, null as AVDictionary?)
        if (opened < 0) return Tags()
        try {
            avformat_find_stream_info(context, null as AVDictionary?)
            val streams = (0 until context.nb_streams()).map(context::streams)
            // An Ogg file hangs its tags off the stream rather than the file.
            val tagged = listOf(context.metadata()) + streams.map { it.metadata() }
            fun tag(name: String) = tagged.firstNotNullOfOrNull { it.value(name) }
            val picture = streams.firstOrNull { it.disposition() and AV_DISPOSITION_ATTACHED_PIC != 0 }?.attached_pic()
            return Tags(
                title = tag("title"),
                artist = tag("artist") ?: tag("album_artist"),
                album = tag("album"),
                seconds = (context.duration() / 1_000_000L).toInt().takeIf { it > 0 },
                cover = picture?.takeIf { it.size() > 0 }?.let {
                    keep(ByteArray(it.size()).also { bytes -> it.data().get(bytes) })
                },
            )
        } finally {
            avformat_close_input(context)
        }
    }

    private fun AVDictionary?.value(name: String): String? {
        if (this == null || isNull) return null
        val entry = av_dict_get(this, BytePointer(name), null, 0) ?: return null
        return entry.value()?.getString(Charsets.UTF_8)?.trim()?.takeIf(String::isNotBlank)
    }

    private fun keep(picture: ByteArray): String? = runCatching {
        val name = MessageDigest.getInstance("SHA-256").digest(picture).take(16).joinToString("") { "%02x".format(it) }
        val file = covers.resolve(name)
        if (!Files.exists(file)) Files.write(file, picture)
        name
    }.getOrNull()
}
