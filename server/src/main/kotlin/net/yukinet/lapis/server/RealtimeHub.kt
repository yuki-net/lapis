package net.yukinet.lapis.server

import io.ktor.websocket.Frame
import io.ktor.websocket.WebSocketSession
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import net.yukinet.lapis.shared.crdt.SyncProtocol
import net.yukinet.lapis.shared.crdt.YrsDoc
import net.yukinet.lapis.shared.crdt.applyTextDiff
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.CopyOnWriteArrayList

/**
 * Server-side realtime hub: one yrs doc per note path, Yjs-compatible
 * WebSocket framing, broadcast to other connections, and debounced flush
 * of the merged text into `content_text` (2s, per docs).
 */
class RealtimeHub(private val service: NodeService) {
    private class NodeDoc(val path: String) {
        val doc = YrsDoc()
        val mutex = Mutex()
        val sessions = CopyOnWriteArrayList<WebSocketSession>()
        var flushJob: Job? = null
    }

    private val docs = ConcurrentHashMap<String, NodeDoc>()
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)

    private fun nodeDoc(path: String): NodeDoc = docs.computeIfAbsent(path) { p ->
        NodeDoc(p).also { entry ->
            val content = runCatching { service.getContent(p) }.getOrNull()
            if (content != null && content.isNotEmpty()) {
                entry.doc.insert("content", 0, content)
            }
        }
    }

    suspend fun handle(session: WebSocketSession, path: String) {
        val entry = nodeDoc(path)
        entry.sessions.add(session)
        try {
            val sv = entry.mutex.withLock { entry.doc.encodeStateVector() }
            session.send(Frame.Binary(true, SyncProtocol.syncStep1(sv)))
            for (frame in session.incoming) {
                if (frame is Frame.Binary) handleMessage(entry, session, frame.data)
            }
        } finally {
            entry.sessions.remove(session)
        }
    }

    private suspend fun handleMessage(entry: NodeDoc, session: WebSocketSession, data: ByteArray) {
        val message = runCatching { SyncProtocol.parse(data) }.getOrNull() ?: return
        when (message) {
            is SyncProtocol.Message.Step1 -> {
                val update = entry.mutex.withLock { entry.doc.encodeUpdate(message.stateVector) }
                session.send(Frame.Binary(true, SyncProtocol.syncStep2(update)))
            }
            is SyncProtocol.Message.Step2 -> applyAndBroadcast(entry, session, message.update, data)
            is SyncProtocol.Message.Update -> applyAndBroadcast(entry, session, message.update, data)
        }
    }

    private suspend fun applyAndBroadcast(
        entry: NodeDoc,
        sender: WebSocketSession,
        update: ByteArray,
        raw: ByteArray,
    ) {
        entry.mutex.withLock { entry.doc.applyUpdate(update) }
        for (other in entry.sessions) {
            if (other != sender) {
                runCatching { other.send(Frame.Binary(true, raw)) }
            }
        }
        scheduleFlush(entry)
    }

    private fun scheduleFlush(entry: NodeDoc) {
        entry.flushJob?.cancel()
        entry.flushJob = scope.launch {
            delay(2_000)
            flush(entry)
        }
    }

    private suspend fun flush(entry: NodeDoc) {
        val text = entry.mutex.withLock { entry.doc.getText("content") }
        val current = runCatching { service.getContent(entry.path) }.getOrNull()
        if (text != current) {
            runCatching { service.writeContent(entry.path, text) }
        }
    }

    suspend fun flushAll() {
        for (entry in docs.values) {
            entry.flushJob?.cancel()
            flush(entry)
        }
    }

    fun hasDoc(path: String): Boolean = docs.containsKey(path)

    /**
     * Merge a REST write into the live CRDT doc (when one exists) so REST and
     * WebSocket clients cannot overwrite each other. Broadcasts the diff.
     */
    suspend fun applyExternalWrite(path: String, content: String) {
        val entry = docs[path] ?: run {
            service.writeContent(path, content)
            return
        }
        val update = entry.mutex.withLock {
            val old = entry.doc.getText("content")
            if (old == content) return@withLock null
            val svBefore = entry.doc.encodeStateVector()
            applyTextDiff(entry.doc, "content", old, content)
            entry.doc.encodeUpdate(svBefore)
        } ?: return
        val frame = Frame.Binary(true, SyncProtocol.update(update))
        for (session in entry.sessions) {
            runCatching { session.send(frame) }
        }
        scheduleFlush(entry)
    }

    fun close() {
        scope.cancel()
        for (entry in docs.values) {
            entry.flushJob?.cancel()
            entry.doc.close()
        }
        docs.clear()
    }
}
