package net.yukinet.lapis.shared.crdt

import io.ktor.client.HttpClient
import io.ktor.client.plugins.websocket.DefaultClientWebSocketSession
import io.ktor.client.plugins.websocket.webSocket
import io.ktor.websocket.Frame
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.SharedFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock

/**
 * Client-side realtime sync for a single Markdown note.
 *
 * Speaks the Yjs-compatible framing in [SyncProtocol] over WebSocket.
 * Local edits are applied to the local yrs doc first, then the incremental
 * update is broadcast, so offline edits merge on reconnect.
 *
 * Note: text indices are UTF-16 code units on both sides (yrs docs are
 * created with OffsetKind.Utf16 in crdt-bridge), so Kotlin String indices
 * pass through unchanged, including surrogate pairs (emoji).
 */
class RealtimeSync(
    private val client: HttpClient,
    baseUrl: String,
    val nodePath: String,
    private val textName: String = "content",
) {
    private val wsBase = baseUrl.replaceFirst("http", "ws") + "/api/v1/ws/nodes"
    private val doc = YrsDoc()
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
    private val mutex = Mutex()
    private var job: Job? = null
    private var generation = 0

    @Volatile
    private var session: DefaultClientWebSocketSession? = null

    /** Last connection error message, for diagnostics (null while healthy). */
    @Volatile
    var lastError: String? = null
        private set

    private val _remoteText = MutableSharedFlow<String>(extraBufferCapacity = 8)
    val remoteText: SharedFlow<String> = _remoteText

    val isConnected: Boolean get() = session != null

    /** Current merged text of the local doc (includes local and remote edits). */
    suspend fun currentText(): String = mutex.withLock { doc.getText(textName) }

    @Synchronized
    fun start() {
        if (job?.isActive == true) return
        val gen = ++generation
        job = scope.launch {
            try {
                client.webSocket(
                    urlString = wsBase,
                    request = { url.parameters.append("path", nodePath) },
                ) {
                    session = this
                    lastError = null
                    send(Frame.Binary(true, SyncProtocol.syncStep1(currentStateVector())))
                    for (frame in incoming) {
                        if (frame is Frame.Binary) handleMessage(frame.data)
                    }
                }
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                // Connection failed or dropped; the repository falls back to REST.
                lastError = e.message ?: e::class.simpleName
            } finally {
                if (generation == gen) {
                    session = null
                    scheduleReconnect(gen)
                }
            }
        }
    }

    private fun scheduleReconnect(gen: Int) {
        scope.launch {
            delay(5_000)
            if (generation == gen) start()
        }
    }

    /** Drop the connection but keep the local doc, so offline edits merge on next [start]. */
    @Synchronized
    fun disconnect() {
        generation++
        job?.cancel()
        job = null
        session = null
    }

    private suspend fun currentStateVector(): ByteArray = mutex.withLock { doc.encodeStateVector() }

    private suspend fun handleMessage(data: ByteArray) {
        val message = runCatching { SyncProtocol.parse(data) }.getOrNull() ?: return
        when (message) {
            is SyncProtocol.Message.Step1 -> {
                val update = mutex.withLock { doc.encodeUpdate(message.stateVector) }
                session?.send(Frame.Binary(true, SyncProtocol.syncStep2(update)))
            }
            is SyncProtocol.Message.Step2 -> applyRemote(message.update)
            is SyncProtocol.Message.Update -> applyRemote(message.update)
        }
    }

    private suspend fun applyRemote(update: ByteArray) {
        val text = mutex.withLock {
            doc.applyUpdate(update)
            doc.getText(textName)
        }
        _remoteText.emit(text)
    }

    /** Apply a local edit (full new text) and broadcast the incremental update. */
    suspend fun sendLocalEdit(newText: String) {
        mutex.withLock {
            val old = doc.getText(textName)
            if (newText == old) return@withLock
            val svBefore = doc.encodeStateVector()
            applyTextDiff(doc, textName, old, newText)
            val update = doc.encodeUpdate(svBefore)
            session?.send(Frame.Binary(true, SyncProtocol.update(update)))
        }
    }

    @Synchronized
    fun stop() {
        disconnect()
        scope.cancel()
        doc.close()
    }
}
