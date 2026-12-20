package net.yukinet.lapis.shared.markdown

import net.yukinet.lapis.shared.model.LinkFormat
import net.yukinet.lapis.shared.model.NodeType
import net.yukinet.lapis.shared.model.fileNameOf
import net.yukinet.lapis.shared.model.normalizeRelativePath
import net.yukinet.lapis.shared.model.parentPathOf

enum class LinkKind { MARKDOWN, MARKDOWN_IMAGE, WIKILINK, WIKILINK_EMBED }

data class MarkdownLink(
    val kind: LinkKind,
    val label: String,
    val target: String,
    val start: Int,
    val end: Int,
) {
    val isImage: Boolean get() = kind == LinkKind.MARKDOWN_IMAGE || kind == LinkKind.WIKILINK_EMBED
}

object MarkdownLinks {
    private val markdownLinkRegex = Regex("(!?)\\[([^\\]]*)]\\(([^)\\s]+)(?:\\s+\"[^\"]*\")?\\)")
    private val wikiLinkRegex = Regex("(!?)\\[\\[([^\\]|#]+)(?:#[^\\]|]*)?(?:\\|([^\\]]+))?]]")

    fun parse(markdown: String): List<MarkdownLink> {
        val links = ArrayList<MarkdownLink>()
        for (match in markdownLinkRegex.findAll(markdown)) {
            val image = match.groupValues[1] == "!"
            links.add(
                MarkdownLink(
                    kind = if (image) LinkKind.MARKDOWN_IMAGE else LinkKind.MARKDOWN,
                    label = match.groupValues[2].ifBlank { match.groupValues[3] },
                    target = match.groupValues[3],
                    start = match.range.first,
                    end = match.range.last + 1,
                ),
            )
        }
        for (match in wikiLinkRegex.findAll(markdown)) {
            val embed = match.groupValues[1] == "!"
            val target = match.groupValues[2].trim()
            val label = match.groupValues[3].trim().ifBlank { fileNameOf(target) }
            links.add(
                MarkdownLink(
                    kind = if (embed) LinkKind.WIKILINK_EMBED else LinkKind.WIKILINK,
                    label = label,
                    target = target,
                    start = match.range.first,
                    end = match.range.last + 1,
                ),
            )
        }
        return links.sortedBy { it.start }
    }

    fun isExternal(target: String): Boolean {
        val lower = target.lowercase()
        return lower.startsWith("http://") ||
            lower.startsWith("https://") ||
            lower.startsWith("mailto:") ||
            lower.startsWith("tel:") ||
            lower.startsWith("data:")
    }

    /**
     * Resolves a relative Markdown path or a wiki link target to a vault node id.
     * `knownPaths` is the set of normalized node ids (e.g. "/notes/a.md").
     */
    fun resolveTarget(
        target: String,
        currentNotePath: String,
        knownPaths: Set<String>,
    ): String? {
        val raw = target.trim().substringBefore('#').substringBefore('?')
        if (raw.isEmpty() || isExternal(raw)) return null
        val decoded = decodePath(raw)

        val candidates = ArrayList<String>()
        if (decoded.startsWith("/")) {
            candidates.add(normalizeRelativePath(decoded))
        } else {
            val baseDir = parentPathOf(currentNotePath)
            candidates.add(normalizeRelativePath(if (baseDir == null) "/$decoded" else "$baseDir/$decoded"))
            candidates.add(normalizeRelativePath("/$decoded"))
        }

        val expanded = ArrayList<String>()
        for (candidate in candidates) {
            expanded.add(candidate)
            if (!candidate.lowercase().endsWith(".md")) {
                expanded.add("$candidate.md")
            }
            if (!candidate.lowercase().endsWith(".excalidraw")) {
                expanded.add("$candidate.excalidraw")
            }
        }
        // Exact match first.
        for (candidate in expanded) {
            val found = knownPaths.firstOrNull { it.equals(candidate, ignoreCase = true) }
            if (found != null) return found
        }
        // Obsidian style basename lookup fallback.
        val wantedName = fileNameOf(decoded).lowercase()
        if (wantedName.isNotEmpty()) {
            val matches = knownPaths.filter { path ->
                val name = fileNameOf(path).lowercase()
                name == wantedName ||
                    name == "$wantedName.md" ||
                    name == "$wantedName.excalidraw"
            }
            if (matches.size == 1) return matches.first()
        }
        return null
    }

    /** Returns a path relative to the current note's directory, using `./` for same/descendant. */
    fun relativePath(fromNotePath: String, toPath: String): String {
        val fromDir = parentPathOf(fromNotePath)?.trim('/')?.split('/')?.filter { it.isNotEmpty() }.orEmpty()
        val toParts = normalizeRelativePath(toPath).trim('/').split('/').filter { it.isNotEmpty() }
        var common = 0
        while (common < fromDir.size && common < toParts.size && fromDir[common] == toParts[common]) {
            common++
        }
        val ups = List(fromDir.size - common) { ".." }
        val downs = toParts.drop(common)
        val joined = (ups + downs).joinToString("/")
        if (joined.isEmpty()) return "./"
        return if (ups.isEmpty()) "./$joined" else joined
    }

    fun encodeRelativePath(path: String): String =
        path.replace(" ", "%20").replace("(", "%28").replace(")", "%29")

    fun formatLink(
        targetPath: String,
        fromNotePath: String,
        format: LinkFormat,
        nodeType: NodeType? = null,
    ): String {
        val name = fileNameOf(targetPath)
        val isImage = nodeType == NodeType.ASSET && isImageName(name)
        return when (format) {
            LinkFormat.MARKDOWN_RELATIVE -> {
                val relative = encodeRelativePath(relativePath(fromNotePath, targetPath))
                if (isImage) "![$name]($relative)" else "[${name.substringBeforeLast('.')}]($relative)"
            }
            LinkFormat.WIKILINK -> {
                val wikiTarget = when {
                    nodeType == NodeType.ASSET -> targetPath.trimStart('/')
                    else -> name.substringBeforeLast('.')
                }
                if (isImage) "![[$wikiTarget]]" else "[[$wikiTarget]]"
            }
        }
    }

    fun isImageName(name: String): Boolean {
        val ext = name.substringAfterLast('.', "").lowercase()
        return ext in setOf("png", "jpg", "jpeg", "webp", "gif", "svg")
    }

    private fun decodePath(path: String): String {
        val out = StringBuilder()
        var i = 0
        while (i < path.length) {
            if (path[i] == '%' && i + 2 < path.length) {
                val hex = path.substring(i + 1, i + 3)
                val code = hex.toIntOrNull(16)
                if (code != null) {
                    out.append(code.toChar())
                    i += 3
                    continue
                }
            }
            out.append(path[i])
            i++
        }
        return out.toString()
    }
}
