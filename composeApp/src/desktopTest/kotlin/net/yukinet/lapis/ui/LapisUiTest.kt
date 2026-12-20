package net.yukinet.lapis.ui

import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.assertCountEquals
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.click
import androidx.compose.ui.test.hasAnyAncestor
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTextInput
import androidx.compose.ui.test.performTextReplacement
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.test.runDesktopComposeUiTest
import androidx.compose.ui.test.swipe
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import kotlinx.serialization.json.Json
import net.yukinet.lapis.App
import net.yukinet.lapis.shared.app.LapisAppController
import net.yukinet.lapis.shared.excalidraw.ExcalidrawDocument
import net.yukinet.lapis.shared.model.AppSettings
import net.yukinet.lapis.shared.model.LinkFormat
import net.yukinet.lapis.shared.model.ThemeMode
import net.yukinet.lapis.shared.model.VaultKind
import net.yukinet.lapis.shared.model.VaultRecord
import net.yukinet.lapis.shared.platform.SettingsStore
import net.yukinet.lapis.shared.platform.normalizeVaultLocation
import java.nio.file.Files
import java.nio.file.Path
import java.util.Base64
import kotlin.test.AfterTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertTrue

@OptIn(ExperimentalTestApi::class)
class LapisUiTest {
    private val tempDirs = ArrayList<Path>()
    private val controllers = ArrayList<LapisAppController>()

    private class MemoryStore(initial: String? = null) : SettingsStore {
        var value: String? = initial
        override fun read(): String? = value
        override fun write(value: String) {
            this.value = value
        }
    }

    @AfterTest
    fun cleanup() {
        controllers.forEach { runCatching { it.close() } }
        tempDirs.forEach { dir ->
            runCatching {
                Files.walk(dir).sorted(Comparator.reverseOrder()).forEach { Files.deleteIfExists(it) }
            }
        }
    }

    private fun createVault(): Path {
        val dir = Files.createTempDirectory("lapis-ui-vault")
        tempDirs.add(dir)
        Files.createDirectories(dir.resolve("assets"))
        Files.writeString(
            dir.resolve("a.md"),
            """
            ---
            title: "テストメモ"
            tags: [demo, 日本語]
            ---

            # テストメモ

            [別メモ](./b.md)

            [[wiki]]

            - 画像: ![サンプル画像](assets/sample.png)
            """.trimIndent(),
        )
        Files.writeString(dir.resolve("b.md"), "# 別メモ\n\n会議の議事録とプロジェクトの予定です。")
        Files.writeString(dir.resolve("wiki.md"), "# Wiki ノート\n\nウィキリンクから開きました。")
        val png = Base64.getDecoder().decode(
            "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==",
        )
        Files.write(dir.resolve("assets/sample.png"), png)
        Files.writeString(
            dir.resolve("drawing.excalidraw"),
            """
            {
              "type": "excalidraw",
              "version": 2,
              "source": "test",
              "customRoot": {"keep": true},
              "elements": [
                {"id":"rect1","type":"rectangle","x":100,"y":100,"width":120,"height":80,"angle":0,"strokeColor":"#2E5BFF","backgroundColor":"#DCE1FF","fillStyle":"solid","strokeWidth":2,"strokeStyle":"solid","roughness":1,"opacity":100,"groupIds":[],"frameId":null,"roundness":null,"seed":1,"version":1,"versionNonce":1,"isDeleted":false,"boundElements":null,"updated":1,"link":null,"locked":false,"customProp":"keep-me"}
              ],
              "appState": {"viewBackgroundColor":"#ffffff","customAppState":42},
              "files": {"file1":{"id":"file1","mimeType":"image/png","dataURL":"data:image/png;base64,AAAA","created":1}}
            }
            """.trimIndent(),
        )
        return dir
    }

    private fun controllerFor(vault: Path?, themeMode: ThemeMode = ThemeMode.DARK): LapisAppController {
        val settings = if (vault == null) {
            AppSettings(themeMode = themeMode)
        } else {
            val location = normalizeVaultLocation(vault.toString())
            AppSettings(
                vaults = listOf(VaultRecord(location, "テスト Vault", location, VaultKind.LOCAL, 1)),
                activeVaultId = location,
                themeMode = themeMode,
                linkFormat = LinkFormat.MARKDOWN_RELATIVE,
                sidebarVisible = true,
            )
        }
        val json = Json { encodeDefaults = true }.encodeToString(
            AppSettings.serializer(),
            settings,
        )
        return LapisAppController(MemoryStore(json)).also { controllers.add(it) }
    }

    private fun awaitActive(controller: LapisAppController) = runBlocking {
        withTimeout(6000) {
            controller.state.first { it.activeVault != null && !it.loading }
        }
    }

    @Test
    fun markdownPreviewLinksImagesGlobalAndInlineSearch() = runDesktopComposeUiTest(width = 1200, height = 840) {
        val vault = createVault()
        val controller = controllerFor(vault)
        awaitActive(controller)
        setContent { App(controller) }
        waitForIdle()

        onNodeWithTag("sidebar-inline").assertIsDisplayed()
        onNodeWithTag("node-row:/a.md").performClick()
        waitUntil(timeoutMillis = 5000) {
            onAllNodes(hasTestTag("markdown-editor")).fetchSemanticsNodes().isNotEmpty()
        }
        waitForIdle()
        onNodeWithText("YAML フロントマター保持").assertExists()
        onNodeWithContentDescription("サンプル画像").assertExists()

        // Relative Markdown link navigation.
        onNodeWithText("別メモ").performClick()
        waitUntil(timeoutMillis = 5000) {
            onAllNodes(hasText("/b.md")).fetchSemanticsNodes().isNotEmpty()
        }

        // Wiki link navigation.
        onNodeWithTag("node-row:/a.md").performClick()
        waitUntil(timeoutMillis = 5000) {
            onAllNodes(hasText("wiki")).fetchSemanticsNodes().isNotEmpty()
        }
        onNodeWithText("wiki").performClick()
        waitUntil(timeoutMillis = 5000) {
            onAllNodes(hasText("/wiki.md")).fetchSemanticsNodes().isNotEmpty()
        }

        // Global search with Japanese partial match.
        onNode(hasText("＋ 検索") and hasAnyAncestor(hasTestTag("sidebar-inline"))).performClick()
        waitForIdle()
        onNodeWithTag("global-search-field").performTextInput("議事")
        waitForIdle()
        waitUntil(timeoutMillis = 5000) {
            onAllNodes(hasTestTag("search-result:/b.md")).fetchSemanticsNodes().isNotEmpty()
        }
        onNodeWithTag("search-result:/b.md").performClick()
        waitUntil(timeoutMillis = 5000) {
            onAllNodes(hasText("/b.md")).fetchSemanticsNodes().isNotEmpty()
        }

        // Inline `+` search and link insertion.
        onNodeWithTag("node-row:/a.md").performClick()
        waitUntil(timeoutMillis = 5000) {
            onAllNodes(hasTestTag("markdown-editor")).fetchSemanticsNodes().isNotEmpty()
        }
        onNodeWithTag("mode-EDIT").performClick()
        waitForIdle()
        onNodeWithTag("markdown-editor").performTextReplacement(
            "---\ntitle: \"テストメモ\"\ntags: [demo, 日本語]\n---\n\nメモ\n+",
        )
        waitForIdle()
        onNodeWithTag("markdown-editor").performTextInput("wiki")
        waitForIdle()
        waitUntil(timeoutMillis = 5000) {
            onAllNodes(hasTestTag("inline-result:/wiki.md")).fetchSemanticsNodes().isNotEmpty()
        }
        onNodeWithTag("inline-result:/wiki.md").performClick()
        waitUntil(timeoutMillis = 6000) {
            vault.resolve("a.md").toFile().readText().contains("[wiki](./wiki.md)")
        }

        // YAML frontmatter is still present unchanged after saving.
        val saved = vault.resolve("a.md").toFile().readText()
        assertTrue(saved.startsWith("---\ntitle: \"テストメモ\"\ntags: [demo, 日本語]\n---\n"))
    }

    @Test
    fun treeCrudTrashRestoreAndExcalidrawEditing() = runDesktopComposeUiTest(width = 1200, height = 840) {
        val vault = createVault()
        val controller = controllerFor(vault)
        awaitActive(controller)
        setContent { App(controller) }
        waitForIdle()

        // Create Markdown note.
        onNode(hasText("＋ 新規メモ") and hasAnyAncestor(hasTestTag("sidebar-inline"))).performClick()
        waitForIdle()
        onNodeWithTag("create-name-field").performTextReplacement("新規メモ")
        onNodeWithText("作成").performClick()
        waitUntil(timeoutMillis = 6000) { vault.resolve("新規メモ.md").toFile().exists() }
        waitUntil(timeoutMillis = 6000) {
            onAllNodes(hasTestTag("node-row:/新規メモ.md")).fetchSemanticsNodes().isNotEmpty()
        }

        // Rename / move through the node menu dialog.
        onNodeWithTag("node-menu:/新規メモ.md").performClick()
        waitForIdle()
        onNodeWithText("リネーム / 移動").performClick()
        waitForIdle()
        onNodeWithTag("rename-name-field").performTextReplacement("改名メモ")
        onNodeWithText("適用").performClick()
        waitUntil(timeoutMillis = 6000) { vault.resolve("改名メモ.md").toFile().exists() }
        assertFalse(vault.resolve("新規メモ.md").toFile().exists())

        // Trash with confirmation, then restore from trash dialog.
        onNodeWithTag("node-menu:/b.md").performClick()
        waitForIdle()
        onNodeWithText("ゴミ箱へ移動").performClick()
        waitForIdle()
        onNodeWithText("ゴミ箱へ").performClick()
        waitUntil(timeoutMillis = 6000) { !vault.resolve("b.md").toFile().exists() }
        waitUntil(timeoutMillis = 6000) { controller.state.value.trash.size == 1 }
        assertTrue(vault.resolve(".lapis/trash").toFile().exists())

        onNode(hasText("ゴミ箱 (", substring = true) and hasAnyAncestor(hasTestTag("sidebar-inline"))).performClick()
        waitForIdle()
        waitUntil(timeoutMillis = 5000) {
            onAllNodes(hasText("復元")).fetchSemanticsNodes().isNotEmpty()
        }
        onNodeWithText("復元").performClick()
        waitUntil(timeoutMillis = 6000) { vault.resolve("b.md").toFile().exists() }
        onNodeWithText("閉じる").performClick()

        // Excalidraw: draw a rectangle and verify lossless save + undo/redo.
        onNodeWithTag("node-row:/drawing.excalidraw").performClick()
        waitUntil(timeoutMillis = 5000) {
            onAllNodes(hasTestTag("excalidraw-canvas")).fetchSemanticsNodes().isNotEmpty()
        }
        waitForIdle()
        onNodeWithContentDescription("矩形").performClick()
        waitForIdle()
        onNodeWithTag("excalidraw-canvas").performTouchInput {
            swipe(
                start = Offset(300f, 300f),
                end = Offset(460f, 430f),
                durationMillis = 200,
            )
        }
        waitUntil(timeoutMillis = 6000) {
            val doc = ExcalidrawDocument.parseOrEmpty(vault.resolve("drawing.excalidraw").toFile().readText())
            doc.renderableElements.size == 2
        }
        val afterDraw = vault.resolve("drawing.excalidraw").toFile().readText()
        val doc = ExcalidrawDocument.parse(afterDraw)
        assertEquals(2, doc.renderableElements.size)
        assertTrue(doc.renderableElements.any { it.type == "rectangle" && it.width > 100f })
        assertTrue(afterDraw.contains("\"customRoot\""))
        assertTrue(afterDraw.contains("\"customAppState\""))
        assertTrue(afterDraw.contains("\"files\""))
        assertTrue(afterDraw.contains("\"customProp\""))

        onNodeWithText("元に戻す").performClick()
        waitUntil(timeoutMillis = 6000) {
            ExcalidrawDocument.parseOrEmpty(vault.resolve("drawing.excalidraw").toFile().readText())
                .renderableElements.size == 1
        }
        onNodeWithText("やり直す").performClick()
        waitUntil(timeoutMillis = 6000) {
            ExcalidrawDocument.parseOrEmpty(vault.resolve("drawing.excalidraw").toFile().readText())
                .renderableElements.size == 2
        }

        // Text tool opens the text dialog and persists the new text element.
        onNodeWithContentDescription("文字").performClick()
        waitForIdle()
        onNodeWithTag("excalidraw-canvas").performTouchInput {
            click(Offset(420f, 520f))
        }
        waitUntil(timeoutMillis = 4000) {
            onAllNodes(hasTestTag("excalidraw-text-field")).fetchSemanticsNodes().isNotEmpty()
        }
        onNodeWithTag("excalidraw-text-field").performTextReplacement("キャンバス文字")
        waitForIdle()
        onNodeWithText("追加").performClick()
        waitForIdle()
        waitUntil(timeoutMillis = 6000) {
            val text = vault.resolve("drawing.excalidraw").toFile().readText()
            text.contains("キャンバス文字") &&
                ExcalidrawDocument.parseOrEmpty(text).renderableElements.size == 3
        }
    }

    @Test
    fun themeAndLinkFormatSettingsAndVaultSelection() = runDesktopComposeUiTest(width = 1100, height = 840) {
        val controller = controllerFor(null, ThemeMode.SYSTEM)
        setContent { App(controller) }
        waitForIdle()
        onNodeWithText("Vault を選択").assertExists()
        onNodeWithText("＋ ローカルフォルダを開く").assertExists()

        val vault = createVault()
        controller.registerLocalVault(vault.toString())
        waitUntil(timeoutMillis = 6000) {
            controller.state.value.activeVault != null && !controller.state.value.loading
        }
        waitForIdle()
        onNodeWithTag("sidebar-inline").assertIsDisplayed()

        onNodeWithContentDescription("設定").performClick()
        waitForIdle()
        onNodeWithText("設定").assertExists()
        onNodeWithText("ライト").performClick()
        assertEquals(ThemeMode.LIGHT, controller.state.value.settings.themeMode)
        onNodeWithText("ダーク").performClick()
        assertEquals(ThemeMode.DARK, controller.state.value.settings.themeMode)
        onNodeWithText("ウィキリンク [[...]]").performClick()
        assertEquals(LinkFormat.WIKILINK, controller.state.value.settings.linkFormat)
        onNodeWithText("標準相対パス").performClick()
        assertEquals(LinkFormat.MARKDOWN_RELATIVE, controller.state.value.settings.linkFormat)
        onNodeWithText("← 戻る").performClick()
        waitForIdle()
        onNodeWithTag("sidebar-inline").assertIsDisplayed()
    }

    @Test
    fun responsiveBreakpointsCompactMediumExpanded() {
        val vault = createVault()

        runDesktopComposeUiTest(width = 520, height = 820) {
            val controller = controllerFor(vault)
            awaitActive(controller)
            setContent { App(controller) }
            waitForIdle()
            onNodeWithTag("compact-bottom-bar").assertIsDisplayed()
            onAllNodes(hasTestTag("medium-rail")).assertCountEquals(0)
            onNodeWithContentDescription("ツリー").performClick()
            waitForIdle()
            waitUntil(timeoutMillis = 4000) {
                onAllNodes(hasText("＋ 新規フォルダ")).fetchSemanticsNodes().isNotEmpty()
            }
            onNodeWithTag("sidebar-drawer").assertIsDisplayed()
        }

        runDesktopComposeUiTest(width = 760, height = 820) {
            val controller = controllerFor(vault)
            awaitActive(controller)
            setContent { App(controller) }
            waitForIdle()
            onNodeWithTag("medium-rail").assertIsDisplayed()
            onAllNodes(hasTestTag("compact-bottom-bar")).assertCountEquals(0)
            onNodeWithText("ツリー").performClick()
            waitForIdle()
            onNodeWithTag("sidebar-drawer").assertIsDisplayed()
            onNode(hasText("＋ 新規フォルダ")).assertIsDisplayed()
        }

        runDesktopComposeUiTest(width = 1100, height = 840) {
            val controller = controllerFor(vault)
            awaitActive(controller)
            setContent { App(controller) }
            waitForIdle()
            onNodeWithTag("sidebar-inline").assertIsDisplayed()
            onNode(hasAnyAncestor(hasTestTag("sidebar-inline")) and hasText("＋ 新規フォルダ"))
                .assertIsDisplayed()
            onAllNodes(hasTestTag("medium-rail")).assertCountEquals(0)
        }
    }
}
