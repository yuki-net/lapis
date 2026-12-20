package net.yukinet.lapis.shared.repository

import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.serialization.json.Json
import net.yukinet.lapis.shared.excalidraw.ExcalidrawDocument
import net.yukinet.lapis.shared.markdown.MarkdownFrontMatter
import net.yukinet.lapis.shared.model.AssetRef
import net.yukinet.lapis.shared.model.NodeType
import net.yukinet.lapis.shared.model.NoteContent
import net.yukinet.lapis.shared.model.SearchFilter
import net.yukinet.lapis.shared.model.SearchHit
import net.yukinet.lapis.shared.model.TrashEntry
import net.yukinet.lapis.shared.model.VaultNode
import net.yukinet.lapis.shared.model.VaultRecord
import net.yukinet.lapis.shared.model.childPath
import net.yukinet.lapis.shared.model.fileNameOf
import net.yukinet.lapis.shared.model.hasExtension
import net.yukinet.lapis.shared.model.mimeTypeFor
import net.yukinet.lapis.shared.model.normalizeRelativePath
import net.yukinet.lapis.shared.model.parentPathOf
import net.yukinet.lapis.shared.model.sanitizeFileName
import net.yukinet.lapis.shared.platform.currentTimeMillis
import net.yukinet.lapis.shared.search.IndexedDocument
import net.yukinet.lapis.shared.search.VaultSearchIndex
import kotlin.random.Random

class LocalVaultRepository(
    override val record: VaultRecord,
    private val backend: VaultStorageBackend,
    private val pollIntervalMs: Long = 1000L,
    startWatching: Boolean = true,
) : VaultRepository {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
    private val mutex = Mutex()
    private val searchIndex = VaultSearchIndex()
    private val indexedSignatures = HashMap<String, Pair<Long, Long>>()
    private val _tree = MutableStateFlow<List<VaultNode>>(emptyList())
    private var lastSignature: String = ""
    private var closed: Boolean = false
    private var watchJob: Job? = null

    override val rootName: String = backend.displayName

    private val json = Json {
        ignoreUnknownKeys = true
        encodeDefaults = true
        prettyPrint = true
    }

    init {
        reloadNow()
        lastSignature = computeSignature()
        if (startWatching) startWatching()
    }

    override fun listTree(): Flow<List<VaultNode>> = _tree.asStateFlow()

    val treeState: StateFlow<List<VaultNode>> get() = _tree.asStateFlow()

    override suspend fun readNote(nodeId: String): NoteContent {
        val path = normalizeRelativePath(nodeId)
        val node = findNode(path) ?: syntheticNode(path)
        val bytes = backend.read(path)
        return when (node.type) {
            NodeType.MD, NodeType.EXCALIDRAW -> NoteContent(
                node = node,
                text = bytes.decodeToString(),
                bytes = bytes,
                mimeType = mimeTypeFor(node.name),
            )
            else -> NoteContent(
                node = node,
                text = null,
                bytes = bytes,
                mimeType = node.mimeType ?: mimeTypeFor(node.name),
            )
        }
    }

    override suspend fun writeNote(nodeId: String, content: String) {
        mutex.withLock {
            val path = normalizeRelativePath(nodeId)
            backend.write(path, content.encodeToByteArray())
            indexedSignatures.remove(path)
            reloadNow()
        }
    }

    override suspend fun createNode(parentId: String?, name: String, type: NodeType): VaultNode {
        return mutex.withLock {
            val parent = parentId?.let(::normalizeRelativePath)?.takeUnless { it == "/" }
            if (parent != null && !backend.exists(parent)) {
                backend.mkdirs(parent)
            }
            val safe = sanitizeFileName(name)
            val finalName = when (type) {
                NodeType.FOLDER -> safe
                NodeType.MD -> if (safe.lowercase().endsWith(".md")) safe else "$safe.md"
                NodeType.EXCALIDRAW -> if (safe.lowercase().endsWith(".excalidraw")) safe else "$safe.excalidraw"
                NodeType.ASSET -> safe
            }
            val path = uniquePath(childPath(parent, finalName))
            when (type) {
                NodeType.FOLDER -> backend.mkdirs(path)
                NodeType.MD -> backend.write(path, ByteArray(0))
                NodeType.EXCALIDRAW -> backend.write(path, ExcalidrawDocument.empty().serialize().encodeToByteArray())
                NodeType.ASSET -> backend.write(path, ByteArray(0))
            }
            reloadNow()
            findNode(path) ?: syntheticNode(path)
        }
    }

    override suspend fun renameOrMove(nodeId: String, newParentId: String?, newName: String): VaultNode {
        return mutex.withLock {
            val source = normalizeRelativePath(nodeId)
            val existing = findNode(source) ?: syntheticNode(source)
            val targetParent = newParentId?.let(::normalizeRelativePath)?.takeUnless { it == "/" }
            val desiredName = run {
                val raw = sanitizeFileName(newName.ifBlank { existing.name })
                if (existing.type == NodeType.FOLDER) {
                    raw
                } else if (!hasExtension(raw)) {
                    val ext = existing.name.substringAfterLast('.', "")
                    if (ext.isNotBlank()) "$raw.$ext" else raw
                } else {
                    raw
                }
            }
            val requested = normalizeRelativePath(childPath(targetParent, desiredName))
            if (requested == source) {
                reloadNow()
                return@withLock existing
            }
            if (existing.type == NodeType.FOLDER &&
                (requested == source || requested.startsWith("$source/"))
            ) {
                throw IllegalArgumentException("Cannot move a folder into itself")
            }
            if (targetParent != null && !backend.exists(targetParent)) backend.mkdirs(targetParent)
            val target = uniquePath(requested)
            backend.move(source, target)
            reloadNow()
            findNode(target) ?: syntheticNode(target)
        }
    }

    override suspend fun trashNode(nodeId: String) {
        mutex.withLock {
            val path = normalizeRelativePath(nodeId)
            if (path == "/" || path.startsWith("/.lapis")) {
                throw IllegalArgumentException("Cannot trash $path")
            }
            val node = findNode(path) ?: syntheticNode(path)
            if (!backend.exists(path)) return@withLock
            val now = currentTimeMillis()
            val id = "${now}_${Random.nextInt(100000, 999999)}"
            val trashDir = "/.lapis/trash"
            backend.mkdirs(trashDir)
            val trashPath = "$trashDir/$id"
            backend.move(path, trashPath)
            val entry = TrashEntry(
                id = id,
                originalPath = path,
                name = node.name,
                type = node.type,
                deletedAt = now,
                trashPath = trashPath,
            )
            backend.write("$trashDir/$id.json", json.encodeToString(TrashEntry.serializer(), entry).encodeToByteArray())
            reloadNow()
        }
    }

    override suspend fun listTrash(): List<TrashEntry> {
        val entries = backend.list("/.lapis/trash")
            .filter { !it.isDirectory && it.name.endsWith(".json") }
            .mapNotNull { raw ->
                runCatching {
                    val text = backend.read(raw.relativePath).decodeToString()
                    json.decodeFromString(TrashEntry.serializer(), text)
                }.getOrNull()
            }
        return entries.sortedByDescending { it.deletedAt }
    }

    override suspend fun restoreNode(trashEntryId: String): VaultNode {
        return mutex.withLock {
            val metaPath = "/.lapis/trash/$trashEntryId.json"
            val entry = runCatching {
                json.decodeFromString(TrashEntry.serializer(), backend.read(metaPath).decodeToString())
            }.getOrElse { throw IllegalArgumentException("Trash entry not found: $trashEntryId") }
            if (!backend.exists(entry.trashPath)) {
                throw IllegalStateException("Trash file is missing: ${entry.trashPath}")
            }
            val parent = parentPathOf(entry.originalPath)
            if (parent != null && !backend.exists(parent)) backend.mkdirs(parent)
            val target = uniquePath(entry.originalPath)
            backend.move(entry.trashPath, target)
            if (backend.exists(metaPath)) backend.delete(metaPath)
            reloadNow()
            findNode(target) ?: syntheticNode(target)
        }
    }

    override suspend fun deletePermanently(trashEntryId: String) {
        mutex.withLock {
            if (trashEntryId.startsWith("/")) {
                val path = normalizeRelativePath(trashEntryId)
                if (backend.exists(path)) backend.delete(path)
                reloadNow()
                return@withLock
            }
            val metaPath = "/.lapis/trash/$trashEntryId.json"
            val entry = runCatching {
                json.decodeFromString(TrashEntry.serializer(), backend.read(metaPath).decodeToString())
            }.getOrNull()
            if (entry != null && backend.exists(entry.trashPath)) backend.delete(entry.trashPath)
            if (backend.exists(metaPath)) backend.delete(metaPath)
            reloadNow()
        }
    }

    override fun search(query: String, typeFilter: SearchFilter, pathPrefix: String?): List<SearchHit> =
        searchIndex.search(query, typeFilter, pathPrefix)

    override suspend fun saveAsset(fileName: String, bytes: ByteArray): AssetRef {
        return mutex.withLock {
            backend.mkdirs("/assets")
            val safe = sanitizeFileName(fileName.ifBlank { "image.png" })
            val path = uniquePath("/assets/$safe")
            backend.write(path, bytes)
            reloadNow()
            AssetRef(nodeId = path, path = path, name = fileNameOf(path))
        }
    }

    override suspend fun refresh() {
        mutex.withLock { reloadNow() }
    }

    override fun close() {
        closed = true
        watchJob?.cancel()
        scope.cancel()
    }

    private fun startWatching() {
        watchJob = scope.launch {
            while (isActive && !closed) {
                delay(pollIntervalMs)
                val signature = runCatching { computeSignature() }.getOrNull() ?: continue
                if (signature != lastSignature) {
                    mutex.withLock {
                        if (!closed) {
                            reloadNow()
                            lastSignature = computeSignature()
                        }
                    }
                }
            }
        }
    }

    private fun reloadNow() {
        val tree = buildTree()
        _tree.value = tree
        updateIndex(tree)
    }

    private fun buildTree(): List<VaultNode> {
        val result = ArrayList<VaultNode>()
        fun walk(parentPath: String, parentId: String?) {
            val entries = runCatching { backend.list(parentPath) }.getOrElse { emptyList() }
                .filterNot { parentPath == "/" && it.name == ".lapis" }
                .sortedWith(
                    compareBy<StorageEntry> { !it.isDirectory }
                        .thenBy { it.name.lowercase() },
                )
            for (entry in entries) {
                val path = normalizeRelativePath(childPath(parentId, entry.name))
                val type = NodeType.fromName(entry.name, entry.isDirectory)
                result.add(
                    VaultNode(
                        id = path,
                        parentId = parentId,
                        name = entry.name,
                        path = path,
                        type = type,
                        sizeBytes = entry.sizeBytes,
                        mimeType = entry.mimeType ?: if (!entry.isDirectory) mimeTypeFor(entry.name) else null,
                        lastModified = entry.lastModified,
                    ),
                )
                if (entry.isDirectory) walk(path, path)
            }
        }
        walk("/", null)
        return result
    }

    private fun updateIndex(tree: List<VaultNode>) {
        val files = tree.filter { !it.isDirectory }
        val filePaths = files.map { it.path }.toSet()
        val removed = indexedSignatures.keys.filter { it !in filePaths }
        for (path in removed) {
            indexedSignatures.remove(path)
            searchIndex.remove(path)
        }
        for (file in files) {
            val signature = file.lastModified to file.sizeBytes
            if (indexedSignatures[file.path] == signature) continue
            val content = when (file.type) {
                NodeType.MD, NodeType.EXCALIDRAW -> runCatching {
                    backend.read(file.path).decodeToString()
                }.getOrElse { "" }
                else -> ""
            }
            val title = if (file.type == NodeType.MD) {
                MarkdownFrontMatter.parse(content).title ?: ""
            } else {
                ""
            }
            searchIndex.put(
                IndexedDocument(
                    path = file.path,
                    name = file.name,
                    type = file.type,
                    content = content,
                    title = title,
                ),
            )
            indexedSignatures[file.path] = signature
        }
    }

    private fun computeSignature(): String {
        val parts = ArrayList<String>()
        fun walk(path: String) {
            val entries = runCatching { backend.list(path) }.getOrElse { return }
                .filterNot { path == "/" && it.name == ".lapis" }
            for (entry in entries) {
                val child = normalizeRelativePath(childPath(if (path == "/") null else path, entry.name))
                parts.add("$child|${entry.isDirectory}|${entry.sizeBytes}|${entry.lastModified}")
                if (entry.isDirectory) walk(child)
            }
        }
        walk("/")
        parts.sort()
        return parts.joinToString("\n")
    }

    private fun findNode(path: String): VaultNode? = _tree.value.firstOrNull { it.path == path }

    private fun syntheticNode(path: String): VaultNode {
        val parent = parentPathOf(path)
        return VaultNode(
            id = path,
            parentId = parent,
            name = fileNameOf(path),
            path = path,
            type = NodeType.fromName(fileNameOf(path), isDirectory = false),
            mimeType = mimeTypeFor(fileNameOf(path)),
        )
    }

    private fun uniquePath(desired: String): String {
        val normalized = normalizeRelativePath(desired)
        if (!backend.exists(normalized)) return normalized
        val parent = parentPathOf(normalized)
        val name = fileNameOf(normalized)
        val dot = name.lastIndexOf('.')
        val base: String
        val ext: String
        if (dot > 0) {
            base = name.substring(0, dot)
            ext = name.substring(dot)
        } else {
            base = name
            ext = ""
        }
        var counter = 1
        while (true) {
            val candidateName = "$base-$counter$ext"
            val candidate = normalizeRelativePath(childPath(parent, candidateName))
            if (!backend.exists(candidate)) return candidate
            counter++
        }
    }
}
