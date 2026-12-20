package net.yukinet.lapis.server

import io.ktor.client.HttpClient
import io.ktor.client.engine.cio.CIO
import io.ktor.client.plugins.contentnegotiation.ContentNegotiation
import io.ktor.client.plugins.websocket.WebSockets
import io.ktor.client.request.post
import io.ktor.client.request.put
import io.ktor.client.request.setBody
import io.ktor.http.ContentType
import io.ktor.http.contentType
import io.ktor.serialization.kotlinx.json.json
import io.ktor.server.cio.CIO as ServerCIO
import io.ktor.server.engine.embeddedServer
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.serialization.json.Json
import net.yukinet.lapis.shared.crdt.RealtimeSync
import net.yukinet.lapis.shared.model.NodeType
import net.yukinet.lapis.shared.remote.CreateNodeRequest
import net.yukinet.lapis.shared.remote.WriteContentRequest
import java.net.ServerSocket
import java.nio.file.Files
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertTrue

class RealtimeSyncTest {

    @Test
    fun twoClientsConvergeThroughServer() = runBlocking {
        val tempDir = Files.createTempDirectory("lapis-rt-test").toFile()
        val port = ServerSocket(0).use { it.localPort }
        val server = embeddedServer(ServerCIO, port = port) {
            module(
                ServerConfig(
                    port = port,
                    databaseUrl = "jdbc:sqlite:${tempDir.absolutePath}/test.sqlite",
                    storageDir = "${tempDir.absolutePath}/uploads",
                ),
            )
        }
        server.start(wait = false)
        val base = "http://localhost:$port"
        try {
            // Seed a note via REST.
            val rest = HttpClient(CIO) {
                install(ContentNegotiation) { json(Json { ignoreUnknownKeys = true }) }
            }
            rest.post("$base/api/v1/nodes") {
                contentType(ContentType.Application.Json)
                setBody(CreateNodeRequest(null, "note", NodeType.MD))
            }
            rest.put("$base/api/v1/nodes/node?path=/note.md") {
                contentType(ContentType.Application.Json)
                setBody(WriteContentRequest("base"))
            }
            rest.close()

            val clientA = HttpClient(CIO) { install(WebSockets) }
            val clientB = HttpClient(CIO) { install(WebSockets) }
            val a = RealtimeSync(clientA, base, "/note.md")
            val b = RealtimeSync(clientB, base, "/note.md")
            val aTexts = mutableListOf<String>()
            val bTexts = mutableListOf<String>()
            val collectA = launch { a.remoteText.collect { aTexts += it } }
            val collectB = launch { b.remoteText.collect { bTexts += it } }

            a.start()
            b.start()
            delay(1_500)
            assertTrue(a.isConnected, "client A should be connected")
            assertTrue(b.isConnected, "client B should be connected")
            assertEquals("base", aTexts.lastOrNull(), "A should receive initial content")
            assertEquals("base", bTexts.lastOrNull(), "B should receive initial content")

            // A edits; B should see it via broadcast.
            a.sendLocalEdit("base from A")
            delay(1_000)
            assertEquals("base from A", bTexts.lastOrNull(), "B should see A's edit")

            // B edits; A should see it via broadcast.
            b.sendLocalEdit("base from A and B")
            delay(1_000)
            assertEquals("base from A and B", aTexts.lastOrNull(), "A should see B's edit")
            assertEquals(a.currentText(), b.currentText(), "both docs converge")

            // Offline edit on B, then reconnect: merge must converge.
            b.disconnect()
            delay(300)
            b.sendLocalEdit("base from A and B plus offline")
            a.sendLocalEdit("base from A and B plus online")
            delay(500)
            b.start()
            delay(1_500)
            val mergedA = a.currentText()
            val mergedB = b.currentText()
            assertEquals(mergedA, mergedB, "offline edit must merge on reconnect")
            assertTrue(mergedB.contains("offline"), "merged text should contain the offline edit")
            assertTrue(mergedB.contains("online"), "merged text should contain the concurrent online edit")
            assertEquals(mergedB, aTexts.lastOrNull(), "A should be broadcast the merged text")

            collectA.cancel()
            collectB.cancel()
            a.stop()
            b.stop()
            clientA.close()
            clientB.close()
        } finally {
            server.stop(1_000, 2_000)
            tempDir.deleteRecursively()
        }
    }
}
