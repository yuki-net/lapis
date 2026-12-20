package net.yukinet.lapis.server

import net.yukinet.lapis.shared.crdt.YrsDoc
import net.yukinet.lapis.shared.crdt.applyTextDiff
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFailsWith

/**
 * JVM-side regression tests for the crdt-bridge JNI layer (loads
 * lapis_crdt.dll via the lapis.crdt.path system property).
 */
class YrsDocJvmTest {

    @Test
    fun japaneseAndEmojiRoundtripThroughJni() {
        val doc = YrsDoc()
        try {
            // Japanese: 3 UTF-8 bytes per char but 1 UTF-16 unit.
            doc.insert("content", 0, "あいうえお")
            doc.insert("content", 5, "X")
            assertEquals("あいうえおX", doc.getText("content"))
            doc.delete("content", 0, 5)
            assertEquals("X", doc.getText("content"))

            // Emoji: surrogate pair = 2 UTF-16 units. Used to crash the host
            // JVM via Modified UTF-8 in the JNI string conversion.
            doc.insert("content", 1, "🎉")
            assertEquals("X🎉", doc.getText("content"))
            doc.delete("content", 1, 2)
            assertEquals("X", doc.getText("content"))
        } finally {
            doc.close()
        }
    }

    @Test
    fun applyTextDiffReplacesJapaneseTextCleanly() {
        val doc = YrsDoc()
        try {
            doc.insert("content", 0, "旧いテキストです。末尾断片が残らないこと")
            applyTextDiff(doc, "content", doc.getText("content"), "新しいテキスト🎉")
            assertEquals("新しいテキスト🎉", doc.getText("content"))
        } finally {
            doc.close()
        }
    }

    @Test
    fun malformedUpdateIsRejectedWithoutCrashing() {
        val doc = YrsDoc()
        try {
            assertFailsWith<IllegalArgumentException> {
                doc.applyUpdate(byteArrayOf(0xff.toByte(), 0x00, 0x13))
            }
            // Doc is untouched and still usable.
            doc.insert("content", 0, "ok")
            assertEquals("ok", doc.getText("content"))
        } finally {
            doc.close()
        }
    }
}
