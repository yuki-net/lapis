package net.yukinet.lapis.shared.repository

import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import net.yukinet.lapis.shared.model.NodeType
import net.yukinet.lapis.shared.model.SearchFilter
import net.yukinet.lapis.shared.model.VaultKind
import net.yukinet.lapis.shared.model.VaultRecord
import net.yukinet.lapis.shared.platform.createVaultBackend
import net.yukinet.lapis.shared.platform.normalizeVaultLocation
import java.nio.file.Files
import java.nio.file.Path
import kotlin.io.path.exists
import kotlin.io.path.readText
import kotlin.test.AfterTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNotNull
import kotlin.test.assertTrue

class LocalVaultRepositoryTest {
    private val tempDirs = ArrayList<Path>()

    private fun newVault(): Pair<Path, LocalVaultRepository> {
        val dir = Files.createTempDirectory("lapis-vault-test")
        tempDirs.add(dir)
        val location = normalizeVaultLocation(dir.toString())
        val repo = LocalVaultRepository(
            record = VaultRecord("test", "test", location, VaultKind.LOCAL),
            backend = createVaultBackend(location),
            pollIntervalMs = 150,
        )
        return dir to repo
    }

    @AfterTest
    fun cleanup() {
        tempDirs.forEach { dir ->
            runCatching {
                Files.walk(dir).sorted(Comparator.reverseOrder()).forEach { Files.deleteIfExists(it) }
            }
        }
    }

    @Test
    fun crudTrashRestoreAndAssets() = runBlocking {
        val (dir, repo) = newVault()
        try {
            assertTrue(repo.listTree().first().isEmpty())

            val folder = repo.createNode(null, "notes", NodeType.FOLDER)
            assertEquals("/notes", folder.path)
            assertEquals(NodeType.FOLDER, folder.type)
            assertTrue(dir.resolve("notes").exists())

            val note = repo.createNode(folder.id, "会議メモ", NodeType.MD)
            assertEquals("/notes/会議メモ.md", note.path)
            val markdown = "---\ntitle: 会議\ntags: [work]\n---\n# 会議メモ\n議事録の本文"
            repo.writeNote(note.id, markdown)
            val read = repo.readNote(note.id)
            assertEquals(markdown, read.text)
            assertEquals(markdown, dir.resolve("notes/会議メモ.md").readText())

            val drawing = repo.createNode(null, "sketch", NodeType.EXCALIDRAW)
            assertEquals("/sketch.excalidraw", drawing.path)
            assertTrue(repo.readNote(drawing.id).text!!.contains("\"elements\""))

            // Search: Japanese partial match, type filter, path prefix.
            assertEquals(note.id, repo.search("議事").firstOrNull()?.nodeId)
            assertEquals(1, repo.search("", SearchFilter.EXCALIDRAW).size)
            assertTrue(repo.search("議事", SearchFilter.EXCALIDRAW).isEmpty())
            assertEquals(note.id, repo.search("", SearchFilter.MD, "/notes").firstOrNull()?.nodeId)

            // Save asset with collision numbering.
            val asset1 = repo.saveAsset("photo.png", byteArrayOf(1, 2, 3))
            val asset2 = repo.saveAsset("photo.png", byteArrayOf(4, 5))
            assertEquals("/assets/photo.png", asset1.path)
            assertEquals("/assets/photo-1.png", asset2.path)
            assertTrue(repo.readNote(asset2.nodeId).bytes!!.contentEquals(byteArrayOf(4, 5)))

            // Rename / move.
            val moved = repo.renameOrMove(note.id, null, "moved")
            assertEquals("/moved.md", moved.path)
            assertFalse(dir.resolve("notes/会議メモ.md").exists())
            assertTrue(dir.resolve("moved.md").exists())
            assertTrue(repo.search("議事").any { it.nodeId == "/moved.md" })

            // Trash moves into .lapis/trash, hidden from tree, restore works.
            repo.trashNode(folder.id)
            val treeAfterTrash = repo.listTree().first()
            assertFalse(treeAfterTrash.any { it.id == "/notes" })
            assertTrue(dir.resolve(".lapis/trash").exists())
            val trash = repo.listTrash()
            assertEquals(1, trash.size)
            assertEquals("/notes", trash.first().originalPath)

            val restored = repo.restoreNode(trash.first().id)
            assertEquals("/notes", restored.path)
            assertTrue(repo.listTree().first().any { it.id == "/notes" })
            assertTrue(repo.listTrash().isEmpty())

            // Trash again and delete permanently.
            repo.trashNode(moved.id)
            val trash2 = repo.listTrash().first()
            repo.deletePermanently(trash2.id)
            assertTrue(repo.listTrash().isEmpty())
            assertFalse(dir.resolve("moved.md").exists())
            assertFalse(dir.resolve(".lapis/trash/${trash2.id}").exists())

            // Tree never exposes .lapis internals.
            assertTrue(repo.listTree().first().none { it.path.startsWith("/.lapis") })
        } finally {
            repo.close()
        }
    }

    @Test
    fun externalFileChangesAreDetectedAndIndexed() = runBlocking {
        val (dir, repo) = newVault()
        try {
            val external = dir.resolve("external.md")
            Files.writeString(external, "# 外部メモ\nきょうの予定")

            val tree = withTimeout(4000) {
                repo.listTree().first { nodes -> nodes.any { it.id == "/external.md" } }
            }
            assertTrue(tree.any { it.id == "/external.md" })

            // Wait for the incremental index update after the tree refresh.
            val deadline = System.currentTimeMillis() + 3000
            var hit = repo.search("きょうの予定").firstOrNull()
            while (hit == null && System.currentTimeMillis() < deadline) {
                delay(50)
                hit = repo.search("予定").firstOrNull()
            }
            assertNotNull(hit)
            assertEquals("/external.md", hit.nodeId)
        } finally {
            repo.close()
        }
    }
}
