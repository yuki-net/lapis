package net.yukinet.lapis.shared.markdown

data class FrontMatter(
    val present: Boolean,
    val raw: String,
    val body: String,
    val fields: Map<String, List<String>> = emptyMap(),
) {
    val title: String? get() = fields["title"]?.firstOrNull()?.takeIf { it.isNotBlank() }
    val tags: List<String>
        get() = fields["tags"].orEmpty().flatMap { value ->
            value.removePrefix("[").removeSuffix("]")
                .split(',')
                .map { it.trim().trim('"', '\'', ' ') }
                .filter { it.isNotEmpty() }
        }
}

object MarkdownFrontMatter {
    /**
     * Splits an optional YAML front matter block from the Markdown body.
     * The raw front matter (including delimiters and line endings) is kept
     * byte-for-byte so it can be written back untouched.
     */
    fun parse(markdown: String): FrontMatter {
        val bom = if (markdown.startsWith("\uFEFF")) "\uFEFF" else ""
        val content = markdown.substring(bom.length)
        val hasStart = content.startsWith("---\r\n") || content.startsWith("---\n")
        if (!hasStart) return FrontMatter(present = false, raw = "", body = markdown)
        val firstLineEnd = content.indexOf('\n', 3)
        if (firstLineEnd < 0) return FrontMatter(present = false, raw = "", body = markdown)

        var lineStart = firstLineEnd + 1
        while (lineStart <= content.length) {
            val lineEnd = content.indexOf('\n', lineStart).let { if (it < 0) content.length else it }
            val line = content.substring(lineStart, lineEnd).trimEnd('\r')
            if (line == "---" || line == "...") {
                val rawEnd = if (lineEnd < content.length) lineEnd + 1 else lineEnd
                val raw = bom + content.substring(0, rawEnd)
                val yamlBody = content.substring(firstLineEnd + 1, lineStart)
                val body = content.substring(rawEnd)
                return FrontMatter(
                    present = true,
                    raw = raw,
                    body = body,
                    fields = parseFields(yamlBody),
                )
            }
            if (lineEnd >= content.length) break
            lineStart = lineEnd + 1
        }
        return FrontMatter(present = false, raw = "", body = markdown)
    }

    fun replaceBody(markdown: String, newBody: String): String {
        val parsed = parse(markdown)
        return if (parsed.present) parsed.raw + newBody else newBody
    }

    fun withoutFrontMatter(markdown: String): String = parse(markdown).body

    private fun parseFields(yaml: String): Map<String, List<String>> {
        val result = LinkedHashMap<String, MutableList<String>>()
        var currentKey: String? = null
        for (rawLine in yaml.lines()) {
            val line = rawLine.trimEnd('\r')
            val trimmed = line.trim()
            if (trimmed.isEmpty() || trimmed.startsWith("#")) continue
            if (trimmed.startsWith("- ") && currentKey != null) {
                result.getOrPut(currentKey) { ArrayList() }.add(unquote(trimmed.removePrefix("- ").trim()))
                continue
            }
            val colon = line.indexOf(':')
            if (colon <= 0) continue
            if (line.startsWith(" ") || line.startsWith("\t")) {
                // Nested mapping values are not needed for Lapis metadata, keep raw body intact.
                continue
            }
            val key = line.substring(0, colon).trim().lowercase()
            val value = line.substring(colon + 1).trim()
            currentKey = key
            val list = result.getOrPut(key) { ArrayList() }
            if (value.isNotEmpty()) list.add(unquote(value))
            if (value.startsWith("[")) {
                // Inline list stays as one value; tags getter split it.
            }
        }
        return result
    }

    private fun unquote(value: String): String {
        if (value.length >= 2) {
            val first = value.first()
            val last = value.last()
            if ((first == '"' && last == '"') || (first == '\'' && last == '\'')) {
                return value.substring(1, value.length - 1)
            }
        }
        return value
    }
}
