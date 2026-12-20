package net.yukinet.lapis.server

import io.ktor.server.cio.CIO
import io.ktor.server.engine.EmbeddedServer
import io.ktor.server.engine.embeddedServer
import kotlinx.coroutines.runBlocking
import net.yukinet.lapis.shared.model.NodeType
import net.yukinet.lapis.shared.model.VaultKind
import net.yukinet.lapis.shared.model.VaultRecord
import net.yukinet.lapis.shared.repository.RemoteVaultRepository
import java.net.ServerSocket
import java.nio.file.Files
import kotlin.test.AfterTest
import kotlin.test.BeforeTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertTrue

class RemoteVaultRepositoryTest {

    private lateinit var server: EmbeddedServer<*, *>
    private lateinit var repo: RemoteVaultRepository
    private lateinit var tempDir: java.io.File

    @BeforeTest
    fun start() {
        tempDir = Files.createTempDirectory("lapis-remote-test").toFile()
        val port = ServerSocket(0).use { it.localPort }
        server = embeddedServer(CIO, port = port) {
            module(
                ServerConfig(
                    port = port,
                    databaseUrl = "jdbc:sqlite:${tempDir.absolutePath}/test.sqlite",
                    storageDir = "${tempDir.absolutePath}/uploads",
                ),
            )
        }
        server.start(wait = false)
        repo = RemoteVaultRepository(
            record = VaultRecord(
                id = "http://localhost:$port",
                name = "test",
                location = "http://localhost:$port",
                kind = VaultKind.REMOTE,
            ),
        )
    }

    @AfterTest
    fun stop() {
        repo.close()
        server.stop(1_000, 2_000)
        tempDir.deleteRecursively()
    }

    @Test
    fun lifecycleOverHttp() = runBlocking {
        repo.refresh()
        assertEquals(0, repo.treeState.value.size)

        val folder = repo.createNode(null, "notes", NodeType.FOLDER)
        assertEquals("/notes", folder.path)
        val note = repo.createNode("/notes", "memo", NodeType.MD)
        assertEquals("/notes/memo.md", note.path)
        assertEquals(2, repo.treeState.value.size)

        repo.writeNote(note.id, "# Title\n本文")
        val read = repo.readNote(note.id)
        assertEquals("# Title\n本文", read.text)

        val hits = repo.search("本文")
        assertEquals(1, hits.size)
        assertEquals("/notes/memo.md", hits.first().path)

        val moved = repo.renameOrMove(note.id, null, "moved")
        assertEquals("/moved.md", moved.path)
        assertEquals(1, repo.search("本文").size)

        val ref = repo.saveAsset("pic.png", byteArrayOf(9, 8, 7))
        assertEquals("/assets/pic.png", ref.path)
        val asset = repo.readNote(ref.nodeId)
        assertTrue(asset.bytes!!.contentEquals(byteArrayOf(9, 8, 7)))

        repo.trashNode(moved.id)
        assertEquals(1, repo.listTrash().size)
        assertEquals(3, repo.treeState.value.size)

        val restored = repo.restoreNode(moved.id)
        assertEquals("/moved.md", restored.path)
        assertEquals(4, repo.treeState.value.size)

        repo.trashNode(moved.id)
        repo.deletePermanently(moved.id)
        assertEquals(0, repo.listTrash().size)
        assertEquals(3, repo.treeState.value.size)
    }
}
