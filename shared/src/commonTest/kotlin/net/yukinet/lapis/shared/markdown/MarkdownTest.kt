package net.yukinet.lapis.shared.markdown

import net.yukinet.lapis.shared.model.LinkFormat
import net.yukinet.lapis.shared.model.NodeType
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNull
import kotlin.test.assertTrue

class MarkdownTest {
    @Test
    fun frontMatterIsParsedAndPreserved() {
        val raw = "---\r\ntitle: \"日記\"\r\ntags: [daily, memo]\r\ncreated: 2026-01-01\r\n---\r\n# 見出し\r\n本文"
        val parsed = MarkdownFrontMatter.parse(raw)
        assertTrue(parsed.present)
        assertEquals("日記", parsed.title)
        assertEquals(listOf("daily", "memo"), parsed.tags)
        assertEquals("# 見出し\r\n本文", parsed.body)
        assertEquals(raw, parsed.raw + parsed.body)
        assertEquals(raw, MarkdownFrontMatter.replaceBody(raw, parsed.body))
    }

    @Test
    fun frontMatterWithUtf8BomIsPreserved() {
        val raw = "\uFEFF---\ntitle: テスト\ntags:\n  - one\n  - two\n---\n本文"
        val parsed = MarkdownFrontMatter.parse(raw)
        assertTrue(parsed.present)
        assertEquals("テスト", parsed.title)
        assertEquals(listOf("one", "two"), parsed.tags)
        assertEquals("\uFEFF---\ntitle: テスト\ntags:\n  - one\n  - two\n---\n", parsed.raw)
        assertEquals("本文", parsed.body)
        assertEquals(raw, parsed.raw + parsed.body)
    }

    @Test
    fun fileWithoutFrontMatterIsNotModified() {
        val raw = "# Memo\n\nplain text"
        val parsed = MarkdownFrontMatter.parse(raw)
        assertFalse(parsed.present)
        assertEquals(raw, parsed.body)
        assertEquals(raw, MarkdownFrontMatter.replaceBody(raw, raw))
    }

    @Test
    fun linksResolveRelativeAndWiki() {
        val known = setOf("/notes/a.md", "/notes/sub/b.md", "/notes/pic.png", "/readme.md")
        assertEquals("/notes/sub/b.md", MarkdownLinks.resolveTarget("./sub/b.md", "/notes/a.md", known))
        assertEquals("/notes/sub/b.md", MarkdownLinks.resolveTarget("sub/b.md", "/notes/a.md", known))
        assertEquals("/readme.md", MarkdownLinks.resolveTarget("../readme.md", "/notes/a.md", known))
        assertEquals("/notes/sub/b.md", MarkdownLinks.resolveTarget("b", "/notes/a.md", known))
        assertEquals("/notes/pic.png", MarkdownLinks.resolveTarget("pic.png", "/notes/a.md", known))
        assertEquals("/notes/a.md", MarkdownLinks.resolveTarget("a", "/readme.md", known))
        assertNull(MarkdownLinks.resolveTarget("https://example.com/x", "/notes/a.md", known))
        assertNull(MarkdownLinks.resolveTarget("missing", "/notes/a.md", known))
    }

    @Test
    fun linksAreParsedIncludingEmbeds() {
        val md = "See [B](./sub/b.md) and [[Target|alias]] and ![[pic.png]] and ![img](assets/pic.png)"
        val links = MarkdownLinks.parse(md)
        assertEquals(4, links.size)
        assertEquals(LinkKind.MARKDOWN, links[0].kind)
        assertEquals("./sub/b.md", links[0].target)
        assertEquals(LinkKind.WIKILINK, links[1].kind)
        assertEquals("Target", links[1].target)
        assertEquals(LinkKind.WIKILINK_EMBED, links[2].kind)
        assertTrue(links[2].isImage)
        assertEquals(LinkKind.MARKDOWN_IMAGE, links[3].kind)
    }

    @Test
    fun linkFormattingDefaultsToRelativeMarkdownAndSupportsWiki() {
        assertEquals(
            "[b](./sub/b.md)",
            MarkdownLinks.formatLink("/notes/sub/b.md", "/notes/a.md", LinkFormat.MARKDOWN_RELATIVE, NodeType.MD),
        )
        assertEquals(
            "[readme](../readme.md)",
            MarkdownLinks.formatLink("/readme.md", "/notes/a.md", LinkFormat.MARKDOWN_RELATIVE, NodeType.MD),
        )
        assertEquals(
            "![[assets/pic.png]]",
            MarkdownLinks.formatLink("/assets/pic.png", "/notes/a.md", LinkFormat.WIKILINK, NodeType.ASSET),
        )
        assertEquals(
            "[[b]]",
            MarkdownLinks.formatLink("/notes/sub/b.md", "/notes/a.md", LinkFormat.WIKILINK, NodeType.MD),
        )
    }
}
