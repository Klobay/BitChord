package com.music.bitchord.desktop

import java.io.ByteArrayOutputStream
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.nio.file.Files
import java.nio.file.Path
import kotlin.io.path.createTempDirectory
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNull

/** A music file on disk is listed by its tags, and by its name only where it has none. */
class DesktopAudioTagsTest {

    @Test
    fun `reads the title, artist, album and length a file carries`() {
        val file = wav("tagged.wav", mapOf("INAM" to "Océan Drive", "IART" to "Nova Hart", "IPRD" to "Afterlight"))
        val tags = DesktopAudioTags.read(file)
        assertEquals("Océan Drive", tags.title)
        assertEquals("Nova Hart", tags.artist)
        assertEquals("Afterlight", tags.album)
        assertEquals(2, tags.seconds)
        assertNull(tags.cover)
    }

    @Test
    fun `says nothing about a file with no tags`() {
        val tags = DesktopAudioTags.read(wav("plain.wav", emptyMap()))
        assertNull(tags.title)
        assertNull(tags.artist)
    }

    @Test
    fun `an unreadable file is nameless rather than an error`() {
        val file = createTempDirectory().resolve("broken.mp3").also { Files.writeString(it, "not music") }
        assertNull(DesktopAudioTags.read(file).title)
    }

    /** Two seconds of silence, with an INFO list. */
    private fun wav(name: String, info: Map<String, String>): Path {
        fun chunk(id: String, body: ByteArray): ByteArray = ByteArrayOutputStream().apply {
            write(id.toByteArray())
            write(ByteBuffer.allocate(4).order(ByteOrder.LITTLE_ENDIAN).putInt(body.size).array())
            write(body)
            if (body.size % 2 == 1) write(0)
        }.toByteArray()
        val format = ByteBuffer.allocate(16).order(ByteOrder.LITTLE_ENDIAN)
            .putShort(1).putShort(1).putInt(8_000).putInt(16_000).putShort(2).putShort(16).array()
        val list = "INFO".toByteArray() +
            info.map { (id, text) -> chunk(id, text.toByteArray() + 0) }.fold(ByteArray(0), ByteArray::plus)
        val body = "WAVE".toByteArray() + chunk("fmt ", format) +
            (if (info.isEmpty()) ByteArray(0) else chunk("LIST", list)) + chunk("data", ByteArray(32_000))
        return createTempDirectory().resolve(name).also { Files.write(it, chunk("RIFF", body)) }
    }
}
