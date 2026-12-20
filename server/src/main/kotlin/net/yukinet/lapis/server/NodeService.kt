package net.yukinet.lapis.server

import net.yukinet.lapis.shared.excalidraw.ExcalidrawDocument
import net.yukinet.lapis.shared.model.AssetRef
import net.yukinet.lapis.shared.model.NodeType
import net.yukinet.lapis.shared.model.SearchHit
import net.yukinet.lapis.shared.model.TrashEntry
import net.yukinet.lapis.shared.model.VaultNode
import net.yukinet.lapis.shared.model.childPath
import net.yukinet.lapis.shared.model.fileNameOf
import net.yukinet.lapis.shared.model.hasExtension
import net.yukinet.lapis.shared.model.mimeTypeFor
import net.yukinet.lapis.shared.model.normalizeRelativePath
import net.yukinet.lapis.shared.model.parentPathOf
import net.yukinet.lapis.shared.model.sanitizeFileName
import org.jetbrains.exposed.sql.ResultRow
import org.jetbrains.exposed.sql.SortOrder
import org.jetbrains.exposed.sql.transactions.transaction
import org.jetbrains.exposed.sql.*
import java.io.File

class LocalStorageProvider(rootDir: String) {
    private val root = File(rootDir).canonicalFile.apply { mkdirs() }

    fun write(key: String, bytes: ByteArray) {
        val file = resolve(key)
        file.parentFile?.mkdirs()
        file.writeBytes(bytes)
    }

    fun read(key: String): ByteArray {
        val file = resolve(key)
        if (!file.isFile) throw NoSuchElementException("Asset file missing: $key")
        return file.readBytes()
    }

    fun delete(key: String) {
        resolve(key).delete()
    }

    fun move(fromKey: String, toKey: String) {
        val from = resolve(fromKey)
        if (!from.isFile) return
        val to = resolve(toKey)
        to.parentFile?.mkdirs()
        if (!from.renameTo(to)) {
            to.writeBytes(from.readBytes())
            from.delete()
        }
    }

    private fun resolve(key: String): File {
        val normalized = normalizeRelativePath(key)
        val file = File(root, normalized.removePrefix("/")).canonicalFile
        if (file.path != root.path && !file.path.startsWith(root.path + File.separator)) {
            throw IllegalArgumentException("Path escapes storage: $key")
        }
        return file
    }
}

class NodeService(private val storage: LocalStorageProvider) {

    fun listTree(): List<VaultNode> = transaction {
        Nodes.selectAll()
            .where { Nodes.deletedAt.isNull() }
            .orderBy(Nodes.path to SortOrder.ASC)
            .map { it.toVaultNode() }
    }

    fun getNode(path: String): VaultNode = transaction {
        findLiveRow(path).toVaultNode()
    }

    fun getContent(path: String): String? = transaction {
        val row = findLiveRow(path)
        if (row[Nodes.nodeType] == NodeType.FOLDER.name) {
            throw IllegalArgumentException("Folder has no content: $path")
        }
        row[Nodes.contentText]
    }

    fun createNode(parentPath: String?, name: String, type: NodeType): VaultNode = transaction {
        val parent = parentPath?.let(::normalizeRelativePath)?.takeUnless { it == "/" }
        if (parent != null) ensureFolder(parent)
        val safe = sanitizeFileName(name)
        val finalName = when (type) {
            NodeType.FOLDER -> safe
            NodeType.MD -> if (safe.lowercase().endsWith(".md")) safe else "$safe.md"
            NodeType.EXCALIDRAW -> if (safe.lowercase().endsWith(".excalidraw")) safe else "$safe.excalidraw"
            NodeType.ASSET -> safe
        }
        val nodePath = uniquePath(childPath(parent, finalName))
        val now = System.currentTimeMillis()
        val content = when (type) {
            NodeType.FOLDER -> null
            NodeType.MD -> ""
            NodeType.EXCALIDRAW -> ExcalidrawDocument.empty().serialize()
            NodeType.ASSET -> null
        }
        if (type == NodeType.ASSET) storage.write(nodePath, ByteArray(0))
        Nodes.insert {
            it[Nodes.path] = nodePath
            it[Nodes.parentPath] = parent
            it[Nodes.name] = fileNameOf(nodePath)
            it[Nodes.nodeType] = type.name
            it[Nodes.mimeType] = if (type == NodeType.FOLDER) null else mimeTypeFor(fileNameOf(nodePath))
            it[Nodes.sizeBytes] = content?.encodeToByteArray()?.size?.toLong() ?: 0L
            it[Nodes.contentText] = content
            it[Nodes.storageKey] = if (type == NodeType.ASSET) nodePath else null
            it[Nodes.version] = 1
            it[Nodes.updatedAt] = now
            it[Nodes.deletedAt] = null
        }
        nodeAt(nodePath).toVaultNode()
    }

    fun writeContent(path: String, content: String): VaultNode = transaction {
        val row = findLiveRow(path)
        if (row[Nodes.nodeType] == NodeType.FOLDER.name) {
            throw IllegalArgumentException("Cannot write content to a folder: $path")
        }
        val now = System.currentTimeMillis()
        Nodes.update({ Nodes.path eq path }) {
            it[Nodes.contentText] = content
            it[Nodes.sizeBytes] = content.encodeToByteArray().size.toLong()
            it[Nodes.version] = row[Nodes.version] + 1
            it[Nodes.updatedAt] = now
        }
        nodeAt(path).toVaultNode()
    }

    fun renameOrMove(path: String, newParentPath: String?, newName: String): VaultNode = transaction {
        val row = findLiveRow(path)
        val type = NodeType.valueOf(row[Nodes.nodeType])
        val targetParent = newParentPath?.let(::normalizeRelativePath)?.takeUnless { it == "/" }
        if (targetParent != null) ensureFolder(targetParent)
        val desiredName = run {
            val raw = sanitizeFileName(newName.ifBlank { row[Nodes.name] })
            if (type == NodeType.FOLDER) {
                raw
            } else if (!hasExtension(raw)) {
                val ext = row[Nodes.name].substringAfterLast('.', "")
                if (ext.isNotBlank()) "$raw.$ext" else raw
            } else {
                raw
            }
        }
        val requested = normalizeRelativePath(childPath(targetParent, desiredName))
        if (requested == path) return@transaction row.toVaultNode()
        if (type == NodeType.FOLDER && requested.startsWith("$path/")) {
            throw IllegalArgumentException("Cannot move a folder into itself")
        }
        val target = uniquePath(requested)
        val now = System.currentTimeMillis()
        val descendants = if (type == NodeType.FOLDER) descendantRows(path, includeDeleted = false) else emptyList()
        Nodes.update({ Nodes.path eq path }) {
            it[Nodes.path] = target
            it[Nodes.parentPath] = targetParent
            it[Nodes.name] = fileNameOf(target)
            it[Nodes.version] = row[Nodes.version] + 1
            it[Nodes.updatedAt] = now
        }
        if (row[Nodes.storageKey] != null) {
            storage.move(path, target)
            Nodes.update({ Nodes.path eq target }) { it[Nodes.storageKey] = target }
        }
        for (descendant in descendants) {
            val oldPath = descendant[Nodes.path]
            val newPath = target + oldPath.removePrefix(path)
            val oldParent = descendant[Nodes.parentPath]
            val newParent = when {
                oldParent == null -> null
                oldParent == path -> target
                else -> target + oldParent.removePrefix(path)
            }
            Nodes.update({ Nodes.path eq oldPath }) {
                it[Nodes.path] = newPath
                it[Nodes.parentPath] = newParent
                it[Nodes.updatedAt] = now
            }
            if (descendant[Nodes.storageKey] != null) {
                storage.move(oldPath, newPath)
                Nodes.update({ Nodes.path eq newPath }) { it[Nodes.storageKey] = newPath }
            }
        }
        nodeAt(target).toVaultNode()
    }

    fun trash(path: String) = transaction {
        if (path == "/" || path.startsWith("/.lapis")) {
            throw IllegalArgumentException("Cannot trash $path")
        }
        val row = findLiveRow(path)
        val now = System.currentTimeMillis()
        for (target in listOf(row) + descendantRows(path, includeDeleted = false)) {
            Nodes.update({ Nodes.path eq target[Nodes.path] }) {
                it[Nodes.deletedAt] = now
                it[Nodes.updatedAt] = now
            }
        }
    }

    fun listTrash(): List<TrashEntry> = transaction {
        val deleted = Nodes.selectAll().where { Nodes.deletedAt.isNotNull() }.toList()
        val deletedPaths = deleted.map { it[Nodes.path] }.toSet()
        deleted
            .filter { row ->
                val parent = row[Nodes.parentPath]
                parent == null || parent !in deletedPaths
            }
            .map { row ->
                TrashEntry(
                    id = row[Nodes.path],
                    originalPath = row[Nodes.path],
                    name = row[Nodes.name],
                    type = NodeType.valueOf(row[Nodes.nodeType]),
                    deletedAt = row[Nodes.deletedAt] ?: 0L,
                    trashPath = row[Nodes.path],
                )
            }
            .sortedByDescending { it.deletedAt }
    }

    fun restore(path: String): VaultNode = transaction {
        val row = Nodes.selectAll().where { Nodes.path eq path }.firstOrNull()
            ?: throw NoSuchElementException("Trash entry not found: $path")
        if (row[Nodes.deletedAt] == null) {
            throw IllegalArgumentException("Node is not in trash: $path")
        }
        for (target in listOf(row) + descendantRows(path, includeDeleted = true)) {
            Nodes.update({ Nodes.path eq target[Nodes.path] }) {
                it[Nodes.deletedAt] = null
            }
        }
        nodeAt(path).toVaultNode()
    }

    fun deletePermanently(path: String) = transaction {
        val row = Nodes.selectAll().where { Nodes.path eq path }.firstOrNull()
            ?: throw NoSuchElementException("Node not found: $path")
        if (row[Nodes.deletedAt] == null) {
            throw IllegalArgumentException("Node is not in trash: $path")
        }
        for (target in listOf(row) + descendantRows(path, includeDeleted = true)) {
            val key = target[Nodes.storageKey]
            if (key != null) storage.delete(key)
            val targetPath = target[Nodes.path]
            Nodes.deleteWhere { sb -> with(sb) { Nodes.path eq targetPath } }
        }
    }

    fun search(query: String, type: NodeType?, pathPrefix: String?): List<SearchHit> = transaction {
        val q = query.trim().lowercase()
        val prefix = pathPrefix?.let(::normalizeRelativePath)
        Nodes.selectAll()
            .where { Nodes.deletedAt.isNull() }
            .toList()
            .filter { row ->
                val nodeType = NodeType.valueOf(row[Nodes.nodeType])
                nodeType != NodeType.FOLDER &&
                    (type == null || nodeType == type) &&
                    (prefix == null || row[Nodes.path].startsWith(prefix))
            }
            .mapNotNull { row ->
                val name = row[Nodes.name]
                val path = row[Nodes.path]
                val content = row[Nodes.contentText].orEmpty()
                val score = when {
                    q.isEmpty() -> 1
                    name.lowercase().contains(q) -> 100
                    path.lowercase().contains(q) -> 50
                    content.lowercase().contains(q) -> 10
                    else -> return@mapNotNull null
                }
                val snippet = if (q.isNotEmpty() && score == 10) {
                    val index = content.lowercase().indexOf(q)
                    content.substring(maxOf(0, index - 20), minOf(content.length, index + q.length + 40))
                        .replace('\n', ' ')
                } else {
                    path
                }
                SearchHit(
                    nodeId = path,
                    name = name,
                    path = path,
                    type = NodeType.valueOf(row[Nodes.nodeType]),
                    snippet = snippet,
                    score = score,
                )
            }
            .sortedWith(compareByDescending<SearchHit> { it.score }.thenBy { it.path })
    }

    fun saveAsset(fileName: String, bytes: ByteArray): AssetRef = transaction {
        ensureFolder("/assets")
        val safe = sanitizeFileName(fileName.ifBlank { "image.png" })
        val nodePath = uniquePath("/assets/$safe")
        storage.write(nodePath, bytes)
        val now = System.currentTimeMillis()
        Nodes.insert {
            it[Nodes.path] = nodePath
            it[Nodes.parentPath] = "/assets"
            it[Nodes.name] = fileNameOf(nodePath)
            it[Nodes.nodeType] = NodeType.ASSET.name
            it[Nodes.mimeType] = mimeTypeFor(fileNameOf(nodePath))
            it[Nodes.sizeBytes] = bytes.size.toLong()
            it[Nodes.contentText] = null
            it[Nodes.storageKey] = nodePath
            it[Nodes.version] = 1
            it[Nodes.updatedAt] = now
            it[Nodes.deletedAt] = null
        }
        AssetRef(nodeId = nodePath, path = nodePath, name = fileNameOf(nodePath))
    }

    fun readAsset(path: String): Pair<ByteArray, String> = transaction {
        val row = findLiveRow(path)
        if (NodeType.valueOf(row[Nodes.nodeType]) != NodeType.ASSET) {
            throw IllegalArgumentException("Not an asset: $path")
        }
        val key = row[Nodes.storageKey]
            ?: throw IllegalStateException("Asset has no storage key: $path")
        storage.read(key) to (row[Nodes.mimeType] ?: mimeTypeFor(row[Nodes.name]))
    }

    private fun findLiveRow(path: String): ResultRow {
        val row = Nodes.selectAll().where { Nodes.path eq path }.firstOrNull()
            ?: throw NoSuchElementException("Node not found: $path")
        if (row[Nodes.deletedAt] != null) throw NoSuchElementException("Node not found: $path")
        return row
    }

    private fun nodeAt(path: String): ResultRow =
        Nodes.selectAll().where { Nodes.path eq path }.firstOrNull()
            ?: throw NoSuchElementException("Node not found: $path")

    private fun descendantRows(path: String, includeDeleted: Boolean): List<ResultRow> {
        val rows = if (includeDeleted) {
            Nodes.selectAll().toList()
        } else {
            Nodes.selectAll().where { Nodes.deletedAt.isNull() }.toList()
        }
        return rows.filter { it[Nodes.path].startsWith("$path/") }
    }

    private fun nodeExists(path: String): Boolean =
        Nodes.selectAll().where { Nodes.path eq path }.firstOrNull() != null

    private fun uniquePath(desired: String): String {
        val normalized = normalizeRelativePath(desired)
        if (!nodeExists(normalized)) return normalized
        val parent = parentPathOf(normalized)
        val name = fileNameOf(normalized)
        val dot = name.lastIndexOf('.')
        val base = if (dot > 0) name.substring(0, dot) else name
        val ext = if (dot > 0) name.substring(dot) else ""
        var counter = 1
        while (true) {
            val candidate = normalizeRelativePath(childPath(parent, "$base-$counter$ext"))
            if (!nodeExists(candidate)) return candidate
            counter++
        }
    }

    private fun ensureFolder(path: String) {
        val normalized = normalizeRelativePath(path)
        if (normalized == "/") return
        val existing = Nodes.selectAll().where { Nodes.path eq normalized }.firstOrNull()
        if (existing != null) {
            if (existing[Nodes.deletedAt] != null) {
                throw IllegalArgumentException("Parent is in trash: $normalized")
            }
            if (NodeType.valueOf(existing[Nodes.nodeType]) != NodeType.FOLDER) {
                throw IllegalArgumentException("Not a folder: $normalized")
            }
            return
        }
        val parent = parentPathOf(normalized)
        if (parent != null) ensureFolder(parent)
        val now = System.currentTimeMillis()
        Nodes.insert {
            it[Nodes.path] = normalized
            it[Nodes.parentPath] = parent
            it[Nodes.name] = fileNameOf(normalized)
            it[Nodes.nodeType] = NodeType.FOLDER.name
            it[Nodes.mimeType] = null
            it[Nodes.sizeBytes] = 0
            it[Nodes.contentText] = null
            it[Nodes.storageKey] = null
            it[Nodes.version] = 1
            it[Nodes.updatedAt] = now
            it[Nodes.deletedAt] = null
        }
    }

    private fun ResultRow.toVaultNode() = VaultNode(
        id = this[Nodes.path],
        parentId = this[Nodes.parentPath],
        name = this[Nodes.name],
        path = this[Nodes.path],
        type = NodeType.valueOf(this[Nodes.nodeType]),
        sizeBytes = this[Nodes.sizeBytes],
        mimeType = this[Nodes.mimeType],
        lastModified = this[Nodes.updatedAt],
    )
}
