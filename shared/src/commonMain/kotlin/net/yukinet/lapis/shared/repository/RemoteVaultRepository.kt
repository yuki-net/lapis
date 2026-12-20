package net.yukinet.lapis.shared.repository

import io.ktor.client.HttpClient
import io.ktor.client.call.body
import io.ktor.client.request.delete
import io.ktor.client.request.get
import io.ktor.client.request.patch
import io.ktor.client.request.post
import io.ktor.client.request.put
import io.ktor.client.request.setBody
import io.ktor.client.statement.HttpResponse
import io.ktor.http.ContentType
import io.ktor.http.contentType
import io.ktor.http.isSuccess
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharedFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import net.yukinet.lapis.shared.crdt.RealtimeSync
import net.yukinet.lapis.shared.markdown.MarkdownFrontMatter
import net.yukinet.lapis.shared.model.AssetRef
import net.yukinet.lapis.shared.model.NodeType
import net.yukinet.lapis.shared.model.NoteContent
import net.yukinet.lapis.shared.model.SearchFilter
import net.yukinet.lapis.shared.model.SearchHit
import net.yukinet.lapis.shared.model.TrashEntry
import net.yukinet.lapis.shared.model.VaultNode
import net.yukinet.lapis.shared.model.VaultRecord
import net.yukinet.lapis.shared.model.mimeTypeFor
import net.yukinet.lapis.shared.platform.createRemoteHttpClient
import net.yukinet.lapis.shared.remote.AssetUploadResponse
import net.yukinet.lapis.shared.remote.CreateNodeRequest
import net.yukinet.lapis.shared.remote.NoteResponse
import net.yukinet.lapis.shared.remote.RenameRequest
import net.yukinet.lapis.shared.remote.TreeResponse
import net.yukinet.lapis.shared.remote.WriteContentRequest
import net.yukinet.lapis.shared.search.IndexedDocument
import net.yukinet.lapis.shared.search.VaultSearchIndex

/** A realtime text update for a specific note path. */
data class RemoteTextUpdate(val nodePath: String, val text: String)

class RemoteVaultRepository(
    override val record: VaultRecord,
    private val client: HttpClient = createRemoteHttpClient(),
) : VaultRepository {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
    private val mutex = Mutex()
    private val searchIndex = VaultSearchIndex()
    private val indexedSignatures = HashMap<String, Pair<Long, Long>>()
    private val _tree = MutableStateFlow<List<VaultNode>>(emptyList())
    private var closed = false

    private var realtime: RealtimeSync? = null
    // replay=1 so a subscriber that attaches after the handshake emission
    // (e.g. the UI subscribing right after readNote) still receives the
    // latest text; consumers must filter by nodePath.
    private val _remoteTextUpdates = MutableSharedFlow<RemoteTextUpdate>(replay = 1, extraBufferCapacity = 8)
    val remoteTextUpdates: SharedFlow<RemoteTextUpdate> = _remoteTextUpdates

    override val rootName: String = record.name

    private val baseUrl: String = record.location.trimEnd('/')

    init {
        check(record.kind == net.yukinet.lapis.shared.model.VaultKind.REMOTE) {
            "RemoteVaultRepository requires a REMOTE VaultRecord"
        }
    }

    override fun listTree(): Flow<List<VaultNode>> = _tree.asStateFlow()

    val treeState: StateFlow<List<VaultNode>> get() = _tree.asStateFlow()

    override suspend fun readNote(nodeId: String): NoteContent {
        val node = _tree.value.firstOrNull { it.id == nodeId }
            ?: throw IllegalArgumentException("Node not found: $nodeId")
        if (node.type == NodeType.ASSET) {
            val response = client.get("$baseUrl/api/v1/assets/file") {
                url.parameters.append("path", nodeId)
            }
            requireSuccess(response)
            return NoteContent(
                node = node,
                bytes = response.body(),
                mimeType = node.mimeType ?: mimeTypeFor(node.name),
            )
        }
        val response = client.get("$baseUrl/api/v1/nodes/node") {
            url.parameters.append("path", nodeId)
        }
        requireSuccess(response)
        val note = response.body<NoteResponse>()
        if (note.node.type == NodeType.MD) {
            startRealtime(nodeId)
        }
        return NoteContent(
            node = note.node,
            text = note.text,
            bytes = note.text?.encodeToByteArray(),
            mimeType = note.node.mimeType ?: mimeTypeFor(note.node.name),
        )
    }

    private fun startRealtime(nodeId: String) {
        val current = realtime
        if (current != null && current.nodePath == nodeId) {
            // Reconnect with the existing doc so offline edits merge on handshake.
            if (!current.isConnected) current.start()
            return
        }
        current?.stop()
        val rt = RealtimeSync(client, baseUrl, nodeId)
        realtime = rt
        rt.start()
        scope.launch {
            rt.remoteText.collect { text ->
                _remoteTextUpdates.emit(RemoteTextUpdate(nodeId, text))
            }
        }
    }

    override suspend fun writeNote(nodeId: String, content: String) {
        mutex.withLock {
            val rt = realtime
            if (rt != null && rt.nodePath == nodeId) {
                // Local doc always (offline queue); WS broadcast when connected.
                rt.sendLocalEdit(content)
                // Durability: REST merges into the server hub doc (idempotent after WS).
                runCatching { restPut(nodeId, content) }
                // Re-index after the server's debounced flush lands in the DB.
                scope.launch {
                    delay(2_500)
                    runCatching { reloadNow() }
                }
                return@withLock
            }
            restPut(nodeId, content)
            reloadNow()
        }
    }

    private suspend fun restPut(nodeId: String, content: String) {
        val response = client.put("$baseUrl/api/v1/nodes/node") {
            url.parameters.append("path", nodeId)
            contentType(ContentType.Application.Json)
            setBody(WriteContentRequest(content))
        }
        requireSuccess(response)
    }

    override suspend fun createNode(parentId: String?, name: String, type: NodeType): VaultNode {
        return mutex.withLock {
            val response = client.post("$baseUrl/api/v1/nodes") {
                contentType(ContentType.Application.Json)
                setBody(CreateNodeRequest(parentPath = parentId, name = name, type = type))
            }
            requireSuccess(response)
            val node = response.body<VaultNode>()
            reloadNow()
            node
        }
    }

    override suspend fun renameOrMove(nodeId: String, newParentId: String?, newName: String): VaultNode {
        return mutex.withLock {
            val response = client.patch("$baseUrl/api/v1/nodes/node") {
                url.parameters.append("path", nodeId)
                contentType(ContentType.Application.Json)
                setBody(RenameRequest(newParentPath = newParentId, newName = newName))
            }
            requireSuccess(response)
            val node = response.body<VaultNode>()
            reloadNow()
            node
        }
    }

    override suspend fun trashNode(nodeId: String) {
        mutex.withLock {
            val response = client.delete("$baseUrl/api/v1/nodes/node") {
                url.parameters.append("path", nodeId)
            }
            requireSuccess(response)
            reloadNow()
        }
    }

    override suspend fun listTrash(): List<TrashEntry> {
        val response = client.get("$baseUrl/api/v1/nodes/trash")
        requireSuccess(response)
        return response.body()
    }

    override suspend fun restoreNode(trashEntryId: String): VaultNode {
        return mutex.withLock {
            val response = client.post("$baseUrl/api/v1/nodes/restore") {
                url.parameters.append("path", trashEntryId)
            }
            requireSuccess(response)
            val node = response.body<VaultNode>()
            reloadNow()
            node
        }
    }

    override suspend fun deletePermanently(trashEntryId: String) {
        mutex.withLock {
            val response = client.delete("$baseUrl/api/v1/nodes/node") {
                url.parameters.append("path", trashEntryId)
                url.parameters.append("permanent", "true")
            }
            requireSuccess(response)
            reloadNow()
        }
    }

    override fun search(query: String, typeFilter: SearchFilter, pathPrefix: String?): List<SearchHit> =
        searchIndex.search(query, typeFilter, pathPrefix)

    override suspend fun saveAsset(fileName: String, bytes: ByteArray): AssetRef {
        return mutex.withLock {
            val response = client.post("$baseUrl/api/v1/assets/upload") {
                url.parameters.append("name", fileName)
                contentType(ContentType.Application.OctetStream)
                setBody(bytes)
            }
            requireSuccess(response)
            val ref = response.body<AssetUploadResponse>().ref
            reloadNow()
            ref
        }
    }

    override suspend fun refresh() {
        mutex.withLock { reloadNow() }
    }

    override fun close() {
        closed = true
        realtime?.stop()
        realtime = null
        scope.cancel()
        client.close()
    }

    private suspend fun reloadNow() {
        if (closed) return
        val response = client.get("$baseUrl/api/v1/nodes/tree")
        requireSuccess(response)
        val tree = response.body<TreeResponse>().nodes
        _tree.value = tree
        updateIndex(tree)
    }

    private suspend fun updateIndex(tree: List<VaultNode>) {
        val files = tree.filter { !it.isDirectory }
        val filePaths = files.map { it.id }.toSet()
        val removed = indexedSignatures.keys.filter { it !in filePaths }
        for (path in removed) {
            indexedSignatures.remove(path)
            searchIndex.remove(path)
        }
        for (file in files) {
            val signature = file.lastModified to file.sizeBytes
            if (indexedSignatures[file.id] == signature) continue
            val content = when (file.type) {
                NodeType.MD, NodeType.EXCALIDRAW -> runCatching {
                    val response = client.get("$baseUrl/api/v1/nodes/node") {
                        url.parameters.append("path", file.id)
                    }
                    if (!response.status.isSuccess()) ""
                    else response.body<NoteResponse>().text.orEmpty()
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
            indexedSignatures[file.id] = signature
        }
    }

    private suspend fun requireSuccess(response: HttpResponse) {
        if (!response.status.isSuccess()) {
            val message = runCatching { response.body<String>() }.getOrNull()
            throw IllegalStateException(
                "Server error ${response.status.value}: ${message?.takeIf { it.isNotBlank() } ?: response.status.description}",
            )
        }
    }
}
