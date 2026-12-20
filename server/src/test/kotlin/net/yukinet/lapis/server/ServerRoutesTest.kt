package net.yukinet.lapis.server

import io.ktor.client.call.body
import io.ktor.client.plugins.contentnegotiation.ContentNegotiation
import io.ktor.client.request.delete
import io.ktor.client.request.get
import io.ktor.client.request.patch
import io.ktor.client.request.post
import io.ktor.client.request.put
import io.ktor.client.request.setBody
import io.ktor.http.ContentType
import io.ktor.http.contentType
import io.ktor.serialization.kotlinx.json.json
import io.ktor.server.testing.testApplication
import kotlinx.serialization.json.Json
import net.yukinet.lapis.shared.model.NodeType
import net.yukinet.lapis.shared.model.TrashEntry
import net.yukinet.lapis.shared.model.VaultNode
import net.yukinet.lapis.shared.remote.AssetUploadResponse
import net.yukinet.lapis.shared.remote.CreateNodeRequest
import net.yukinet.lapis.shared.remote.NoteResponse
import net.yukinet.lapis.shared.remote.RenameRequest
import net.yukinet.lapis.shared.remote.SearchResponse
import net.yukinet.lapis.shared.remote.TreeResponse
import net.yukinet.lapis.shared.remote.WriteContentRequest
import java.nio.file.Files
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertTrue

class ServerRoutesTest {

    @Test
    fun fullLifecycleOverRest() = testApplication {
        val tempDir = Files.createTempDirectory("lapis-server-test").toFile()
        application {
            module(
                ServerConfig(
                    port = 0,
                    databaseUrl = "jdbc:sqlite:${tempDir.absolutePath}/test.sqlite",
                    storageDir = "${tempDir.absolutePath}/uploads",
                ),
            )
        }
        val client = createClient {
            install(ContentNegotiation) {
                json(Json { ignoreUnknownKeys = true })
            }
        }

        assertEquals("ok", client.get("/healthz").body())

        val folder = client.post("/api/v1/nodes") {
            contentType(ContentType.Application.Json)
            setBody(CreateNodeRequest(null, "notes", NodeType.FOLDER))
        }.body<VaultNode>()
        assertEquals("/notes", folder.path)
        assertEquals(NodeType.FOLDER, folder.type)

        val note = client.post("/api/v1/nodes") {
            contentType(ContentType.Application.Json)
            setBody(CreateNodeRequest("/notes", "memo", NodeType.MD))
        }.body<VaultNode>()
        assertEquals("/notes/memo.md", note.path)
        assertEquals("/notes", note.parentId)

        client.put("/api/v1/nodes/node?path=/notes/memo.md") {
            contentType(ContentType.Application.Json)
            setBody(WriteContentRequest("# Hello\n世界"))
        }
        val readBack = client.get("/api/v1/nodes/node?path=/notes/memo.md").body<NoteResponse>()
        assertEquals("# Hello\n世界", readBack.text)

        val tree = client.get("/api/v1/nodes/tree").body<TreeResponse>()
        assertEquals(2, tree.nodes.size)

        val hits = client.get("/api/v1/search?q=世界").body<SearchResponse>()
        assertEquals(1, hits.hits.size)
        assertEquals("/notes/memo.md", hits.hits.first().path)

        val moved = client.patch("/api/v1/nodes/node?path=/notes/memo.md") {
            contentType(ContentType.Application.Json)
            setBody(RenameRequest(null, "moved"))
        }.body<VaultNode>()
        assertEquals("/moved.md", moved.path)

        client.delete("/api/v1/nodes/node?path=/moved.md")
        val trash = client.get("/api/v1/nodes/trash").body<List<TrashEntry>>()
        assertEquals(1, trash.size)
        assertEquals("/moved.md", trash.first().originalPath)
        assertEquals(1, client.get("/api/v1/nodes/tree").body<TreeResponse>().nodes.size)

        val restored = client.post("/api/v1/nodes/restore?path=/moved.md").body<VaultNode>()
        assertEquals("/moved.md", restored.path)
        assertEquals(2, client.get("/api/v1/nodes/tree").body<TreeResponse>().nodes.size)

        val bytes = byteArrayOf(1, 2, 3, 4)
        val ref = client.post("/api/v1/assets/upload?name=pic.png") {
            contentType(ContentType.Application.OctetStream)
            setBody(bytes)
        }.body<AssetUploadResponse>().ref
        assertEquals("/assets/pic.png", ref.path)
        val downloaded = client.get("/api/v1/assets/file?path=/assets/pic.png").body<ByteArray>()
        assertTrue(downloaded.contentEquals(bytes))

        client.delete("/api/v1/nodes/node?path=/moved.md")
        client.delete("/api/v1/nodes/node?path=/moved.md&permanent=true")
        assertEquals(0, client.get("/api/v1/nodes/trash").body<List<TrashEntry>>().size)

        val missing = client.get("/api/v1/nodes/node?path=/moved.md")
        assertEquals(io.ktor.http.HttpStatusCode.NotFound, missing.status)

        tempDir.deleteRecursively()
    }
}
