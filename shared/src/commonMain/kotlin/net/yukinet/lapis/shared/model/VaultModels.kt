package net.yukinet.lapis.shared.model

import kotlinx.serialization.Serializable

@Serializable
enum class NodeType {
    FOLDER,
    MD,
    EXCALIDRAW,
    ASSET;

    companion object {
        fun fromName(name: String, isDirectory: Boolean): NodeType {
            if (isDirectory) return FOLDER
            val lower = name.lowercase()
            return when {
                lower.endsWith(".md") || lower.endsWith(".markdown") -> MD
                lower.endsWith(".excalidraw") -> EXCALIDRAW
                else -> ASSET
            }
        }
    }
}

@Serializable
data class VaultNode(
    val id: String,
    val parentId: String?,
    val name: String,
    val path: String,
    val type: NodeType,
    val sizeBytes: Long = 0,
    val mimeType: String? = null,
    val lastModified: Long = 0,
) {
    val isDirectory: Boolean get() = type == NodeType.FOLDER
}

data class NoteContent(
    val node: VaultNode,
    val text: String? = null,
    val bytes: ByteArray? = null,
    val mimeType: String? = null,
)

@Serializable
data class AssetRef(
    val nodeId: String,
    val path: String,
    val name: String,
)

enum class SearchFilter(val label: String) {
    ALL("すべて"),
    MD(".md"),
    EXCALIDRAW(".excalidraw"),
    ASSET("画像・添付");

    fun accepts(type: NodeType): Boolean = when (this) {
        ALL -> true
        MD -> type == NodeType.MD
        EXCALIDRAW -> type == NodeType.EXCALIDRAW
        ASSET -> type == NodeType.ASSET
    }
}

@Serializable
data class SearchHit(
    val nodeId: String,
    val name: String,
    val path: String,
    val type: NodeType,
    val snippet: String,
    val score: Int,
)

@Serializable
data class TrashEntry(
    val id: String,
    val originalPath: String,
    val name: String,
    val type: NodeType,
    val deletedAt: Long,
    val trashPath: String,
)

@Serializable
enum class VaultKind {
    LOCAL,
    REMOTE,
}

@Serializable
data class VaultRecord(
    val id: String,
    val name: String,
    val location: String,
    val kind: VaultKind = VaultKind.LOCAL,
    val lastUsedAt: Long = 0,
)

@Serializable
enum class ThemeMode {
    SYSTEM,
    LIGHT,
    DARK,
}

@Serializable
enum class LinkFormat {
    MARKDOWN_RELATIVE,
    WIKILINK,
}

@Serializable
data class AppSettings(
    val vaults: List<VaultRecord> = emptyList(),
    val activeVaultId: String? = null,
    val themeMode: ThemeMode = ThemeMode.SYSTEM,
    val linkFormat: LinkFormat = LinkFormat.MARKDOWN_RELATIVE,
    val sidebarVisible: Boolean = true,
)

fun mimeTypeFor(fileName: String): String {
    val ext = fileName.substringAfterLast('.', "").lowercase()
    return when (ext) {
        "png" -> "image/png"
        "jpg", "jpeg" -> "image/jpeg"
        "webp" -> "image/webp"
        "gif" -> "image/gif"
        "svg" -> "image/svg+xml"
        "pdf" -> "application/pdf"
        "json", "excalidraw" -> "application/json"
        "md", "markdown" -> "text/markdown"
        "txt" -> "text/plain"
        else -> "application/octet-stream"
    }
}

fun normalizeRelativePath(path: String): String {
    val raw = path.replace('\\', '/').trim()
    val parts = ArrayList<String>()
    for (part in raw.split('/')) {
        when (part) {
            "", "." -> Unit
            ".." -> if (parts.isNotEmpty()) parts.removeAt(parts.lastIndex)
            else -> parts.add(part)
        }
    }
    return "/" + parts.joinToString("/")
}

fun parentPathOf(path: String): String? {
    val normalized = normalizeRelativePath(path)
    if (normalized == "/") return null
    val index = normalized.lastIndexOf('/')
    return when {
        index <= 0 -> null
        else -> normalized.substring(0, index)
    }
}

fun childPath(parentId: String?, name: String): String {
    val parent = parentId?.let(::normalizeRelativePath)?.takeUnless { it == "/" }
    return if (parent == null) "/$name" else "$parent/$name"
}

fun fileNameOf(path: String): String = normalizeRelativePath(path).substringAfterLast('/')

fun sanitizeFileName(name: String): String {
    val cleaned = name.replace('\\', '_').replace('/', '_').trim().trim('.')
    return cleaned.ifBlank { "untitled" }
}

fun hasExtension(name: String): Boolean {
    val lastSegment = name.substringAfterLast('/')
    return lastSegment.contains('.') && !lastSegment.startsWith('.')
}

fun normalizeRemoteUrl(raw: String): String {
    val trimmed = raw.trim().trimEnd('/')
    val withScheme = when {
        trimmed.startsWith("http://") || trimmed.startsWith("https://") -> trimmed
        else -> "http://$trimmed"
    }
    return withScheme.trimEnd('/')
}
