package net.yukinet.lapis.shared.search

import net.yukinet.lapis.shared.model.NodeType
import net.yukinet.lapis.shared.model.SearchFilter
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertTrue

class SearchTest {
    @Test
    fun inlineTriggerFiresOnlyAtLineStartOrAfterWhitespace() {
        assertTrue(InlineSearchTrigger.evaluate("+", 1).active)
        assertTrue(InlineSearchTrigger.evaluate("メモ +会議", 6).active)
        assertEquals("会議", InlineSearchTrigger.evaluate("メモ +会議", 6).query)
        assertTrue(InlineSearchTrigger.evaluate("line1\n+", 7).active)

        assertFalse(InlineSearchTrigger.evaluate("1+2", 3).active)
        assertFalse(InlineSearchTrigger.evaluate("C++", 3).active)
        assertFalse(InlineSearchTrigger.evaluate("https://example.com/?q=+a", "https://example.com/?q=+a".length).active)
        assertFalse(InlineSearchTrigger.evaluate("++", 2).active)
        assertFalse(InlineSearchTrigger.evaluate("+foo bar", 8).active)
    }

    @Test
    fun inlineSelectionReplacesTriggerToken() {
        val text = "メモ +会議 です"
        val state = InlineSearchTrigger.evaluate(text, 6)
        assertTrue(state.active)
        val (newText, cursor) = InlineSearchTrigger.applySelection(text, state, "[[会議録]]")
        assertEquals("メモ [[会議録]] です", newText)
        assertEquals(10, cursor)
    }

    @Test
    fun searchIndexSupportsJapanesePartialMatchAndFilters() {
        val index = VaultSearchIndex()
        index.put(IndexedDocument("/notes/meeting.md", "meeting.md", NodeType.MD, "# 会議メモ\n議事録を書く", "会議メモ"))
        index.put(IndexedDocument("/draw/sketch.excalidraw", "sketch.excalidraw", NodeType.EXCALIDRAW, """{"elements":[]}"""))
        index.put(IndexedDocument("/assets/photo.png", "photo.png", NodeType.ASSET, ""))
        index.put(IndexedDocument("/notes/english.md", "english.md", NodeType.MD, "Project meeting notes"))

        assertEquals("/notes/meeting.md", index.search("議事").first().path)
        assertEquals("/notes/meeting.md", index.search("会議メモ").first().path)
        assertEquals("/notes/english.md", index.search("project").first().path)
        assertEquals(2, index.search("meet").size)
        assertEquals(1, index.search("", SearchFilter.EXCALIDRAW).size)
        assertEquals("/draw/sketch.excalidraw", index.search("", SearchFilter.EXCALIDRAW).first().path)
        assertEquals(1, index.search("", SearchFilter.ASSET).size)
        assertEquals(0, index.search("会議", SearchFilter.ASSET).size)
        assertEquals(1, index.search("", SearchFilter.MD, "/notes/english").size)

        index.remove("/notes/meeting.md")
        assertTrue(index.search("議事").isEmpty())
    }
}
