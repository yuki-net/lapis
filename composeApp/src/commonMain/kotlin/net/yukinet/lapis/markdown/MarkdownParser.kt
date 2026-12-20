package net.yukinet.lapis.markdown

sealed interface MarkdownBlock {
    data class Heading(val level: Int, val text: String) : MarkdownBlock
    data class Paragraph(val text: String) : MarkdownBlock
    data class CodeBlock(val language: String, val code: String) : MarkdownBlock
    data class Quote(val text: String) : MarkdownBlock
    data class ListBlock(val items: List<ListItem>) : MarkdownBlock
    data class Table(val header: List<String>, val rows: List<List<String>>) : MarkdownBlock
    data class ImageBlock(val alt: String, val target: String) : MarkdownBlock
    data object HorizontalRule : MarkdownBlock
}

data class ListItem(val indent: Int, val ordered: Boolean, val number: Int, val text: String)

data class InlineSpan(
    val text: String,
    val bold: Boolean = false,
    val italic: Boolean = false,
    val code: Boolean = false,
    val strike: Boolean = false,
    val linkTarget: String? = null,
    val isImage: Boolean = false,
)

object MarkdownParser {
    private val headingRegex = Regex("^(#{1,6})\\s+(.*?)\\s*#*$")
    private val listRegex = Regex("^(\\s*)([-*+]|(\\d+)[.)])\\s+(.*)$")
    private val imageLineRegex = Regex("^!\\[([^\\]]*)]\\(([^)\\s]+)\\)$")
    private val wikiImageLineRegex = Regex("^!\\[\\[([^\\]|]+)(?:\\|([^\\]]+))?]]$")
    private val tableSeparatorRegex = Regex("^\\s*\\|?\\s*:?-{2,}:?\\s*(\\|\\s*:?-{2,}:?\\s*)+\\|?\\s*$")

    fun parseBlocks(markdownBody: String): List<MarkdownBlock> {
        val lines = markdownBody.replace("\r\n", "\n").lines()
        val blocks = ArrayList<MarkdownBlock>()
        var i = 0
        while (i < lines.size) {
            val line = lines[i]
            val trimmed = line.trim()
            if (trimmed.isEmpty()) {
                i++
                continue
            }
            if (trimmed.startsWith("```") || trimmed.startsWith("~~~")) {
                val fence = trimmed.take(3)
                val language = trimmed.removePrefix(fence).trim()
                val code = ArrayList<String>()
                i++
                while (i < lines.size && !lines[i].trim().startsWith(fence)) {
                    code.add(lines[i])
                    i++
                }
                if (i < lines.size) i++
                blocks.add(MarkdownBlock.CodeBlock(language, code.joinToString("\n")))
                continue
            }
            val heading = headingRegex.matchEntire(trimmed)
            if (heading != null) {
                blocks.add(MarkdownBlock.Heading(heading.groupValues[1].length, heading.groupValues[2]))
                i++
                continue
            }
            if (Regex("^(\\*{3,}|-{3,}|_{3,})$").matches(trimmed)) {
                blocks.add(MarkdownBlock.HorizontalRule)
                i++
                continue
            }
            val image = imageLineRegex.matchEntire(trimmed)
            if (image != null) {
                blocks.add(MarkdownBlock.ImageBlock(image.groupValues[1], image.groupValues[2]))
                i++
                continue
            }
            val wikiImage = wikiImageLineRegex.matchEntire(trimmed)
            if (wikiImage != null) {
                blocks.add(
                    MarkdownBlock.ImageBlock(
                        alt = wikiImage.groupValues[2].ifBlank { wikiImage.groupValues[1] },
                        target = wikiImage.groupValues[1].trim(),
                    ),
                )
                i++
                continue
            }
            if (trimmed.startsWith(">")) {
                val quoteLines = ArrayList<String>()
                while (i < lines.size && lines[i].trim().startsWith(">")) {
                    quoteLines.add(lines[i].trim().removePrefix(">").trimStart())
                    i++
                }
                blocks.add(MarkdownBlock.Quote(quoteLines.joinToString("\n")))
                continue
            }
            if (listRegex.matches(line)) {
                val items = ArrayList<ListItem>()
                while (i < lines.size) {
                    val match = listRegex.matchEntire(lines[i]) ?: break
                    val indent = match.groupValues[1].replace("\t", "    ").length
                    val marker = match.groupValues[2]
                    val ordered = marker.first().isDigit()
                    val number = match.groupValues[3].toIntOrNull() ?: 1
                    items.add(ListItem(indent, ordered, number, match.groupValues[4]))
                    i++
                }
                blocks.add(MarkdownBlock.ListBlock(items))
                continue
            }
            // GFM table
            if (line.contains('|') && i + 1 < lines.size && tableSeparatorRegex.matches(lines[i + 1])) {
                val header = splitTableRow(line)
                i += 2
                val rows = ArrayList<List<String>>()
                while (i < lines.size && lines[i].contains('|') && lines[i].trim().isNotEmpty()) {
                    rows.add(splitTableRow(lines[i]))
                    i++
                }
                blocks.add(MarkdownBlock.Table(header, rows))
                continue
            }
            val paragraph = ArrayList<String>()
            while (i < lines.size) {
                val current = lines[i]
                val t = current.trim()
                if (t.isEmpty()) break
                if (paragraph.isNotEmpty() && (
                        t.startsWith("```") || t.startsWith("~~~") ||
                            headingRegex.matches(t) || t.startsWith(">") ||
                            listRegex.matches(current) || imageLineRegex.matches(t) ||
                            wikiImageLineRegex.matches(t)
                        )
                ) break
                paragraph.add(current.trimEnd())
                i++
            }
            if (paragraph.isNotEmpty()) {
                blocks.add(MarkdownBlock.Paragraph(paragraph.joinToString("\n")))
            } else {
                i++
            }
        }
        return blocks
    }

    private fun splitTableRow(line: String): List<String> {
        val trimmed = line.trim().trim('|')
        val cells = ArrayList<String>()
        val current = StringBuilder()
        var escaped = false
        for (ch in trimmed) {
            when {
                escaped -> {
                    current.append(ch)
                    escaped = false
                }
                ch == '\\' -> escaped = true
                ch == '|' -> {
                    cells.add(current.toString().trim())
                    current.clear()
                }
                else -> current.append(ch)
            }
        }
        cells.add(current.toString().trim())
        return cells
    }

    fun parseInline(
        text: String,
        bold: Boolean = false,
        italic: Boolean = false,
        strike: Boolean = false,
    ): List<InlineSpan> {
        val spans = ArrayList<InlineSpan>()
        val buffer = StringBuilder()
        fun flush() {
            if (buffer.isNotEmpty()) {
                spans.add(InlineSpan(buffer.toString(), bold = bold, italic = italic, strike = strike))
                buffer.clear()
            }
        }
        var i = 0
        while (i < text.length) {
            val ch = text[i]
            when {
                ch == '`' -> {
                    val end = text.indexOf('`', i + 1)
                    if (end > i) {
                        flush()
                        spans.add(InlineSpan(text.substring(i + 1, end), code = true))
                        i = end + 1
                    } else {
                        buffer.append(ch)
                        i++
                    }
                }
                text.startsWith("![", i) -> {
                    val parsed = parseLinkAt(text, i, image = true)
                    if (parsed != null) {
                        flush()
                        spans.add(parsed.first)
                        i = parsed.second
                    } else {
                        buffer.append(ch)
                        i++
                    }
                }
                ch == '[' && text.startsWith("[[", i) -> {
                    val end = text.indexOf("]]", i + 2)
                    if (end > i) {
                        flush()
                        val inner = text.substring(i + 2, end)
                        val target = inner.substringBefore('|').trim()
                        val label = inner.substringAfter('|', "").ifBlank { target }
                        spans.add(InlineSpan(label, linkTarget = target, bold = bold, italic = italic))
                        i = end + 2
                    } else {
                        buffer.append(ch)
                        i++
                    }
                }
                ch == '[' -> {
                    val parsed = parseLinkAt(text, i, image = false)
                    if (parsed != null) {
                        flush()
                        spans.add(parsed.first)
                        i = parsed.second
                    } else {
                        buffer.append(ch)
                        i++
                    }
                }
                text.startsWith("**", i) || text.startsWith("__", i) -> {
                    val marker = text.substring(i, i + 2)
                    val end = text.indexOf(marker, i + 2)
                    if (end > i + 2) {
                        flush()
                        spans.addAll(parseInline(text.substring(i + 2, end), bold = true, italic = italic, strike = strike))
                        i = end + 2
                    } else {
                        buffer.append(ch)
                        i++
                    }
                }
                text.startsWith("~~", i) -> {
                    val end = text.indexOf("~~", i + 2)
                    if (end > i + 2) {
                        flush()
                        spans.addAll(parseInline(text.substring(i + 2, end), bold = bold, italic = italic, strike = true))
                        i = end + 2
                    } else {
                        buffer.append(ch)
                        i++
                    }
                }
                (ch == '*' || ch == '_') && !(i + 1 < text.length && text[i + 1] == ch) -> {
                    val end = text.indexOf(ch, i + 1)
                    if (end > i + 1) {
                        flush()
                        spans.addAll(parseInline(text.substring(i + 1, end), bold = bold, italic = true, strike = strike))
                        i = end + 1
                    } else {
                        buffer.append(ch)
                        i++
                    }
                }
                text.startsWith("http://", i) || text.startsWith("https://", i) -> {
                    var end = i
                    while (end < text.length && !text[end].isWhitespace() && text[end] !in ")]>") end++
                    flush()
                    val url = text.substring(i, end)
                    spans.add(InlineSpan(url, linkTarget = url, bold = bold, italic = italic, strike = strike))
                    i = end
                }
                else -> {
                    buffer.append(ch)
                    i++
                }
            }
        }
        flush()
        return spans
    }

    private fun parseLinkAt(text: String, start: Int, image: Boolean): Pair<InlineSpan, Int>? {
        val labelStart = start + if (image) 2 else 1
        val labelEnd = text.indexOf(']', labelStart)
        if (labelEnd < 0 || labelEnd + 1 >= text.length || text[labelEnd + 1] != '(') return null
        val targetEnd = text.indexOf(')', labelEnd + 2)
        if (targetEnd < 0) return null
        val label = text.substring(labelStart, labelEnd)
        val target = text.substring(labelEnd + 2, targetEnd).trim().substringBefore(' ')
        if (target.isBlank()) return null
        return InlineSpan(
            text = label.ifBlank { target },
            linkTarget = target,
            isImage = image,
        ) to (targetEnd + 1)
    }
}
