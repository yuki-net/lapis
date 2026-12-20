package net.yukinet.lapis.ui

import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.focusable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DrawerValue
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalDrawerSheet
import androidx.compose.material3.ModalNavigationDrawer
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.VerticalDivider
import androidx.compose.material3.rememberDrawerState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.isCtrlPressed
import androidx.compose.ui.input.key.isMetaPressed
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import net.yukinet.lapis.excalidraw.ExcalidrawEditorView
import net.yukinet.lapis.platform.loadImageBitmap
import net.yukinet.lapis.shared.app.LapisAppController
import net.yukinet.lapis.shared.app.LapisUiState
import net.yukinet.lapis.shared.markdown.MarkdownFrontMatter
import net.yukinet.lapis.shared.model.NodeType
import net.yukinet.lapis.shared.model.TrashEntry
import net.yukinet.lapis.shared.model.VaultNode
import net.yukinet.lapis.shared.model.normalizeRelativePath

private enum class Breakpoint { COMPACT, MEDIUM, EXPANDED }

@Composable
fun WorkspaceScreen(
    state: LapisUiState,
    controller: LapisAppController,
    onOpenSettings: () -> Unit,
) {
    val vault = state.activeVault ?: return
    val tree = state.tree
    val scope = rememberCoroutineScope()
    val rootFocus = remember { FocusRequester() }

    var selectedNodeId by remember(vault.id) { mutableStateOf<String?>(null) }
    var loadedNodeId by remember(vault.id) { mutableStateOf<String?>(null) }
    var currentText by remember(vault.id) { mutableStateOf("") }
    var currentBytes by remember(vault.id) { mutableStateOf<ByteArray?>(null) }
    var dirty by remember(vault.id) { mutableStateOf(false) }
    var isLoading by remember(vault.id) { mutableStateOf(false) }
    var mdMode by remember { mutableStateOf(MarkdownMode.SPLIT) }
    var expandedFolders by remember(vault.id) { mutableStateOf(setOf<String>()) }
    var rightDrawerOpen by remember { mutableStateOf(false) }
    var modalTreeOpen by remember { mutableStateOf(false) }
    var searchOpen by remember { mutableStateOf(false) }
    var createType by remember { mutableStateOf<NodeType?>(null) }
    var createName by remember { mutableStateOf("") }
    var renameNode by remember { mutableStateOf<VaultNode?>(null) }
    var renameName by remember { mutableStateOf("") }
    var renameParent by remember { mutableStateOf("") }
    var trashCandidate by remember { mutableStateOf<VaultNode?>(null) }
    var trashDialogOpen by remember { mutableStateOf(false) }
    var confirmTrashDeleteId by remember { mutableStateOf<String?>(null) }

    val selectedNode = selectedNodeId?.let { id -> tree.firstOrNull { it.id == id } }
    val drawerState = rememberDrawerState(DrawerValue.Closed)

    fun expandAncestors(nodeId: String) {
        val byId = tree.associateBy { it.id }
        val add = LinkedHashSet<String>()
        var parent = byId[nodeId]?.parentId
        while (parent != null) {
            add.add(parent)
            parent = byId[parent]?.parentId
        }
        if (add.isNotEmpty()) expandedFolders = expandedFolders + add
    }

    fun selectNode(nodeId: String?) {
        if (nodeId == selectedNodeId) return
        val id = loadedNodeId
        if (id != null && dirty) {
            controller.writeNoteAsync(id, currentText)
            dirty = false
        }
        selectedNodeId = nodeId
        loadedNodeId = null
        if (nodeId != null) expandAncestors(nodeId) else {
            currentText = ""
            currentBytes = null
        }
    }

    fun flushSave() {
        val id = loadedNodeId
        if (id != null && dirty) {
            controller.writeNoteAsync(id, currentText)
            dirty = false
        }
    }

    LaunchedEffect(selectedNodeId, vault.id) {
        val nodeId = selectedNodeId
        if (nodeId == null) {
            loadedNodeId = null
            currentText = ""
            currentBytes = null
            isLoading = false
            dirty = false
            return@LaunchedEffect
        }
        isLoading = true
        val content = controller.readNote(nodeId)
        if (content != null) {
            currentText = content.text ?: ""
            currentBytes = content.bytes
            loadedNodeId = nodeId
            dirty = false
        } else {
            loadedNodeId = null
            currentText = ""
            currentBytes = null
        }
        isLoading = false
    }

    // Debounced autosave for Markdown / Excalidraw.
    LaunchedEffect(currentText, dirty, loadedNodeId) {
        val id = loadedNodeId
        if (dirty && id != null) {
            delay(450)
            val text = currentText
            val ok = controller.writeNote(id, text)
            if (ok && loadedNodeId == id && currentText == text) {
                dirty = false
            }
        }
    }

    // Remote realtime updates: apply when the editor is clean (not mid-edit).
    LaunchedEffect(loadedNodeId, vault.id) {
        val updates = controller.remoteTextUpdates() ?: return@LaunchedEffect
        updates.collect { update ->
            if (update.nodePath == loadedNodeId && !dirty && update.text != currentText) {
                currentText = update.text
                currentBytes = null
            }
        }
    }

    LaunchedEffect(tree, selectedNodeId) {
        val id = selectedNodeId
        if (id != null && id == loadedNodeId && tree.none { it.id == id }) {
            selectedNodeId = null
            loadedNodeId = null
            currentText = ""
            currentBytes = null
            dirty = false
        }
    }

    LaunchedEffect(modalTreeOpen) {
        if (modalTreeOpen) drawerState.open() else drawerState.close()
    }
    LaunchedEffect(drawerState.isOpen) {
        if (!drawerState.isOpen) modalTreeOpen = false
    }

    LaunchedEffect(Unit) {
        runCatching { rootFocus.requestFocus() }
    }

    fun openCreateDialog(type: NodeType) {
        createType = type
        createName = when (type) {
            NodeType.MD -> "新規メモ"
            NodeType.EXCALIDRAW -> "お絵描き"
            else -> "新規フォルダ"
        }
    }

    fun openRenameDialog(node: VaultNode) {
        renameNode = node
        renameName = node.name
        renameParent = node.parentId ?: "/"
    }

    fun openTrashDialog() {
        trashDialogOpen = true
        confirmTrashDeleteId = null
        scope.launch { controller.refresh() }
    }

    fun openNodeFromSearch(nodeId: String) {
        val node = tree.firstOrNull { it.id == nodeId }
        if (node?.isDirectory == true) {
            expandedFolders = expandedFolders + node.id
        } else {
            selectNode(nodeId)
        }
        searchOpen = false
        modalTreeOpen = false
    }

    BoxWithConstraints(modifier = Modifier.fillMaxSize()) {
        val breakpoint = when {
            maxWidth < 600.dp -> Breakpoint.COMPACT
            maxWidth < 840.dp -> Breakpoint.MEDIUM
            else -> Breakpoint.EXPANDED
        }

        Box(
            modifier = Modifier
                .fillMaxSize()
                .focusRequester(rootFocus)
                .focusable()
                .onPreviewKeyEvent { event ->
                    if (event.type != KeyEventType.KeyDown) return@onPreviewKeyEvent false
                    val command = event.isCtrlPressed || event.isMetaPressed
                    when {
                        command && event.key == Key.K -> {
                            searchOpen = true
                            true
                        }
                        command && event.key == Key.S -> {
                            val id = loadedNodeId
                            if (id != null && dirty) {
                                dirty = false
                                scope.launch { controller.writeNote(id, currentText) }
                            }
                            true
                        }
                        event.key == Key.Escape && searchOpen -> {
                            searchOpen = false
                            true
                        }
                        else -> false
                    }
                },
        ) {
            ModalNavigationDrawer(
                drawerState = drawerState,
                gesturesEnabled = breakpoint != Breakpoint.EXPANDED,
                drawerContent = {
                    if (breakpoint != Breakpoint.EXPANDED) {
                        ModalDrawerSheet(
                            modifier = Modifier.width(310.dp),
                            drawerShape = RoundedCornerShape(topEnd = 24.dp, bottomEnd = 24.dp),
                        ) {
                            SidebarContent(
                                vaultName = vault.name,
                                vaultKind = vault.kind,
                                tree = tree,
                                trashCount = state.trash.size,
                                selectedNodeId = selectedNodeId,
                                expandedFolders = expandedFolders,
                                onToggleFolder = { id ->
                                    expandedFolders = if (id in expandedFolders) expandedFolders - id else expandedFolders + id
                                },
                                onSelectNode = { id ->
                                    selectNode(id)
                                    modalTreeOpen = false
                                },
                                onOpenSearch = {
                                    searchOpen = true
                                    modalTreeOpen = false
                                },
                                onCreateNode = { type ->
                                    modalTreeOpen = false
                                    openCreateDialog(type)
                                },
                                onRename = { node ->
                                    modalTreeOpen = false
                                    openRenameDialog(node)
                                },
                                onTrash = { node ->
                                    modalTreeOpen = false
                                    trashCandidate = node
                                },
                                onOpenTrash = {
                                    modalTreeOpen = false
                                    openTrashDialog()
                                },
                                onSwitchVault = {
                                    modalTreeOpen = false
                                    controller.leaveVaultAfterSave(loadedNodeId, currentText, dirty)
                                },
                                onOpenSettings = {
                                    modalTreeOpen = false
                                    flushSave()
                                    onOpenSettings()
                                },
                                testTag = "sidebar-drawer",
                            )
                        }
                    }
                },
            ) {
                Column(modifier = Modifier.fillMaxSize()) {
                    WorkspaceTopBar(
                        compact = breakpoint == Breakpoint.COMPACT,
                        vaultName = vault.name,
                        selectedNode = selectedNode,
                        mdMode = mdMode,
                        sidebarVisible = state.settings.sidebarVisible,
                        themeMode = state.settings.themeMode,
                        onToggleTree = { modalTreeOpen = true },
                        onToggleSidebar = { controller.setSidebarVisible(!state.settings.sidebarVisible) },
                        onModeChange = { mdMode = it },
                        onToggleDrawer = { rightDrawerOpen = !rightDrawerOpen },
                        onToggleTheme = {
                            controller.setThemeMode(
                                if (state.settings.themeMode == net.yukinet.lapis.shared.model.ThemeMode.DARK) {
                                    net.yukinet.lapis.shared.model.ThemeMode.LIGHT
                                } else {
                                    net.yukinet.lapis.shared.model.ThemeMode.DARK
                                },
                            )
                        },
                        onOpenTrash = ::openTrashDialog,
                        onOpenSettings = {
                            flushSave()
                            onOpenSettings()
                        },
                    )
                    Row(modifier = Modifier.weight(1f).fillMaxWidth()) {
                        if (breakpoint == Breakpoint.EXPANDED && state.settings.sidebarVisible) {
                            SidebarContent(
                                vaultName = vault.name,
                                vaultKind = vault.kind,
                                tree = tree,
                                trashCount = state.trash.size,
                                selectedNodeId = selectedNodeId,
                                expandedFolders = expandedFolders,
                                onToggleFolder = { id ->
                                    expandedFolders = if (id in expandedFolders) expandedFolders - id else expandedFolders + id
                                },
                                onSelectNode = { selectNode(it) },
                                onOpenSearch = { searchOpen = true },
                                onCreateNode = { openCreateDialog(it) },
                                onRename = { openRenameDialog(it) },
                                onTrash = { trashCandidate = it },
                                onOpenTrash = ::openTrashDialog,
                                onSwitchVault = {
                                    controller.leaveVaultAfterSave(loadedNodeId, currentText, dirty)
                                },
                                onOpenSettings = {
                                    flushSave()
                                    onOpenSettings()
                                },
                                modifier = Modifier
                                    .width(272.dp)
                                    .background(MaterialTheme.colorScheme.surfaceContainerLow),
                                testTag = "sidebar-inline",
                            )
                            VerticalDivider(color = MaterialTheme.colorScheme.outlineVariant)
                        }
                        if (breakpoint == Breakpoint.MEDIUM) {
                            MediumRail(
                                onOpenTree = { modalTreeOpen = true },
                                onOpenSearch = { searchOpen = true },
                                onCreateNote = { openCreateDialog(NodeType.MD) },
                                onCreateDrawing = { openCreateDialog(NodeType.EXCALIDRAW) },
                                onOpenTrash = ::openTrashDialog,
                                onSwitchVault = {
                                    controller.leaveVaultAfterSave(loadedNodeId, currentText, dirty)
                                },
                                onOpenSettings = {
                                    flushSave()
                                    onOpenSettings()
                                },
                            )
                            VerticalDivider(color = MaterialTheme.colorScheme.outlineVariant)
                        }
                        Box(
                            modifier = Modifier
                                .weight(1f)
                                .fillMaxHeight()
                                .background(MaterialTheme.colorScheme.surfaceContainerLowest),
                        ) {
                            val node = selectedNode
                            when {
                                selectedNodeId == null -> EmptyWorkspace(
                                    onCreateNote = { openCreateDialog(NodeType.MD) },
                                    onCreateDrawing = { openCreateDialog(NodeType.EXCALIDRAW) },
                                    onOpenSearch = { searchOpen = true },
                                )
                                isLoading || loadedNodeId != selectedNodeId || node == null -> Box(
                                    modifier = Modifier.fillMaxSize(),
                                    contentAlignment = Alignment.Center,
                                ) {
                                    CircularProgressIndicator()
                                }
                                node.type == NodeType.MD -> key(loadedNodeId) {
                                    MarkdownEditorPane(
                                        initialText = currentText,
                                        currentNotePath = node.path,
                                        nodes = tree,
                                        linkFormat = state.settings.linkFormat,
                                        mode = mdMode,
                                        dirty = dirty,
                                        onTextChange = { newText ->
                                            currentText = newText
                                            dirty = true
                                        },
                                        onSearch = { query, filter -> controller.search(query, filter) },
                                        onSaveAsset = { name, bytes -> controller.saveAsset(name, bytes) },
                                        onLoadAsset = { nodeId -> controller.readNote(nodeId)?.bytes },
                                        onOpenNode = { targetId ->
                                            val target = tree.firstOrNull { it.id == targetId }
                                            if (target?.isDirectory == true) {
                                                expandedFolders = expandedFolders + target.id
                                            } else {
                                                selectNode(targetId)
                                            }
                                        },
                                        onError = { controller.reportError(it) },
                                    )
                                }
                                node.type == NodeType.EXCALIDRAW -> key(loadedNodeId) {
                                    ExcalidrawEditorView(
                                        initialText = currentText,
                                        onChange = { newText ->
                                            currentText = newText
                                            dirty = true
                                        },
                                    )
                                }
                                else -> AssetPreview(node = node, bytes = currentBytes)
                            }
                        }
                        if (breakpoint == Breakpoint.EXPANDED && rightDrawerOpen) {
                            VerticalDivider(color = MaterialTheme.colorScheme.outlineVariant)
                            RightDrawerContent(
                                vaultName = vault.name,
                                node = selectedNode,
                                text = currentText,
                                treeCount = tree.size,
                                onClose = { rightDrawerOpen = false },
                                modifier = Modifier
                                    .width(300.dp)
                                    .fillMaxHeight()
                                    .background(MaterialTheme.colorScheme.surfaceContainerLow),
                            )
                        }
                    }
                    if (breakpoint == Breakpoint.COMPACT) {
                        CompactBottomBar(
                            onOpenTree = { modalTreeOpen = true },
                            onOpenSearch = { searchOpen = true },
                            onCreate = { openCreateDialog(NodeType.MD) },
                        )
                    }
                }
            }

            if (rightDrawerOpen && breakpoint != Breakpoint.EXPANDED) {
                Dialog(
                    onDismissRequest = { rightDrawerOpen = false },
                    properties = DialogProperties(usePlatformDefaultWidth = false),
                ) {
                    Box(Modifier.fillMaxSize().padding(20.dp), contentAlignment = Alignment.Center) {
                        Surface(
                            modifier = Modifier.widthIn(max = 420.dp).fillMaxWidth().heightIn(max = 640.dp),
                            shape = MaterialTheme.shapes.large,
                            color = MaterialTheme.colorScheme.surfaceContainerLow,
                            tonalElevation = 4.dp,
                        ) {
                            RightDrawerContent(
                                vaultName = vault.name,
                                node = selectedNode,
                                text = currentText,
                                treeCount = tree.size,
                                onClose = { rightDrawerOpen = false },
                            )
                        }
                    }
                }
            }
        }
    }

    // Dialogs
    val currentCreateType = createType
    if (currentCreateType != null) {
        AlertDialog(
            onDismissRequest = { createType = null },
            title = {
                Text(
                    when (currentCreateType) {
                        NodeType.MD -> "新規メモ"
                        NodeType.EXCALIDRAW -> "新規お絵描き"
                        else -> "新規フォルダ"
                    },
                )
            },
            text = {
                OutlinedTextField(
                    value = createName,
                    onValueChange = { createName = it },
                    label = { Text("名前") },
                    singleLine = true,
                    modifier = Modifier.testTag("create-name-field"),
                )
            },
            confirmButton = {
                TextButton(
                    enabled = createName.isNotBlank(),
                    onClick = {
                        val type = currentCreateType
                        val name = createName
                        val parentId: String? = selectedNode?.let { if (it.isDirectory) it.id else it.parentId }
                        createType = null
                        flushSave()
                        scope.launch {
                            val node = controller.createNode(parentId, name, type)
                            if (node != null) {
                                if (node.isDirectory) {
                                    expandedFolders = expandedFolders + node.id
                                } else {
                                    loadedNodeId = null
                                    selectedNodeId = node.id
                                    if (node.parentId != null) expandedFolders = expandedFolders + node.parentId!!
                                }
                            }
                        }
                    },
                ) { Text("作成") }
            },
            dismissButton = {
                TextButton(onClick = { createType = null }) { Text("キャンセル") }
            },
        )
    }

    val nodeToRename = renameNode
    if (nodeToRename != null) {
        AlertDialog(
            onDismissRequest = { renameNode = null },
            title = { Text("リネーム / 移動") },
            text = {
                Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                    OutlinedTextField(
                        value = renameName,
                        onValueChange = { renameName = it },
                        label = { Text("新しい名前") },
                        singleLine = true,
                        modifier = Modifier.testTag("rename-name-field"),
                    )
                    OutlinedTextField(
                        value = renameParent,
                        onValueChange = { renameParent = it },
                        label = { Text("移動先フォルダ (/ はルート)") },
                        singleLine = true,
                        modifier = Modifier.testTag("rename-parent-field"),
                    )
                }
            },
            confirmButton = {
                TextButton(
                    enabled = renameName.isNotBlank(),
                    onClick = {
                        val node = nodeToRename
                        val name = renameName
                        val parentInput = renameParent.trim()
                        val targetParent = if (parentInput.isBlank() || parentInput == "/") null else normalizeRelativePath(parentInput)
                        renameNode = null
                        flushSave()
                        scope.launch {
                            val renamed = controller.renameOrMove(node.id, targetParent, name)
                            if (renamed != null) {
                                if (selectedNodeId == node.id) {
                                    loadedNodeId = null
                                    selectedNodeId = renamed.id
                                    expandAncestors(renamed.id)
                                }
                            }
                        }
                    },
                ) { Text("適用") }
            },
            dismissButton = {
                TextButton(onClick = { renameNode = null }) { Text("キャンセル") }
            },
        )
    }

    val nodeToTrash = trashCandidate
    if (nodeToTrash != null) {
        AlertDialog(
            onDismissRequest = { trashCandidate = null },
            title = { Text("ゴミ箱へ移動") },
            text = {
                Text("「${nodeToTrash.name}」を ${vault.name}/.lapis/trash/ へ移動します。あとから設定画面のゴミ箱導線で復元できます。")
            },
            confirmButton = {
                TextButton(onClick = {
                    val node = nodeToTrash
                    trashCandidate = null
                    flushSave()
                    scope.launch {
                        val ok = controller.trashNode(node.id)
                        if (ok && selectedNodeId == node.id) {
                            selectedNodeId = null
                            loadedNodeId = null
                            currentText = ""
                            currentBytes = null
                            dirty = false
                        }
                    }
                }) { Text("ゴミ箱へ") }
            },
            dismissButton = {
                TextButton(onClick = { trashCandidate = null }) { Text("キャンセル") }
            },
        )
    }

    if (trashDialogOpen) {
        TrashDialog(
            entries = state.trash,
            confirmDeleteId = confirmTrashDeleteId,
            onConfirmDeleteChange = { confirmTrashDeleteId = it },
            onRestore = { entry ->
                scope.launch {
                    val restored = controller.restoreNode(entry.id)
                    if (restored != null) {
                        if (restored.parentId != null) expandedFolders = expandedFolders + restored.parentId!!
                    }
                }
            },
            onDeletePermanently = { entry ->
                scope.launch {
                    controller.deletePermanently(entry.id)
                    confirmTrashDeleteId = null
                }
            },
            onDismiss = { trashDialogOpen = false },
        )
    }

    if (searchOpen) {
        GlobalSearchDialog(
            onDismiss = { searchOpen = false },
            onSearch = { query, filter -> controller.search(query, filter) },
            onOpenNode = ::openNodeFromSearch,
        )
    }
}

@Composable
private fun WorkspaceTopBar(
    compact: Boolean,
    vaultName: String,
    selectedNode: VaultNode?,
    mdMode: MarkdownMode,
    sidebarVisible: Boolean,
    themeMode: net.yukinet.lapis.shared.model.ThemeMode,
    onToggleTree: () -> Unit,
    onToggleSidebar: () -> Unit,
    onModeChange: (MarkdownMode) -> Unit,
    onToggleDrawer: () -> Unit,
    onToggleTheme: () -> Unit,
    onOpenTrash: () -> Unit,
    onOpenSettings: () -> Unit,
) {
    val colors = MaterialTheme.colorScheme
    var menuOpen by remember { mutableStateOf(false) }
    Surface(color = colors.surfaceContainerLow) {
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .height(58.dp)
                .padding(horizontal = 8.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(4.dp),
        ) {
            if (compact) {
                TopBarButton("≡", "ツリー", onClick = onToggleTree)
            } else {
                TopBarButton("☰", if (sidebarVisible) "サイドバーを閉じる" else "サイドバーを開く", onClick = onToggleSidebar)
            }
            Column(modifier = Modifier.weight(1f)) {
                Text(
                    selectedNode?.name ?: vaultName,
                    style = MaterialTheme.typography.titleSmall,
                    fontWeight = FontWeight.SemiBold,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
                Text(
                    selectedNode?.path ?: "ファイルを選択してください",
                    style = MaterialTheme.typography.labelSmall,
                    color = colors.onSurfaceVariant,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
            if (!compact && selectedNode?.type == NodeType.MD) {
                Row(horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                    for (mode in MarkdownMode.entries) {
                        val selected = mdMode == mode
                        Surface(
                            shape = MaterialTheme.shapes.small,
                            color = if (selected) colors.primaryContainer else Color.Transparent,
                            modifier = Modifier
                                .clip(MaterialTheme.shapes.small)
                                .testTag("mode-${mode.name}")
                                .clickable { onModeChange(mode) },
                        ) {
                            Text(
                                mode.label,
                                style = MaterialTheme.typography.labelMedium,
                                color = if (selected) colors.onPrimaryContainer else colors.onSurfaceVariant,
                                modifier = Modifier.padding(horizontal = 10.dp, vertical = 6.dp),
                            )
                        }
                    }
                }
            }
            if (!compact) {
                TopBarButton("詳細", "詳細", onClick = onToggleDrawer)
                TopBarButton("テーマ", "テーマ切替", onClick = onToggleTheme)
                TopBarButton("設定", "設定", onClick = onOpenSettings)
            } else {
                Box {
                    TopBarButton("⋯", "メニュー", onClick = { menuOpen = true })
                    DropdownMenu(expanded = menuOpen, onDismissRequest = { menuOpen = false }) {
                        if (selectedNode?.type == NodeType.MD) {
                            for (mode in MarkdownMode.entries) {
                                DropdownMenuItem(
                                    text = { Text("表示: ${mode.label}") },
                                    onClick = {
                                        menuOpen = false
                                        onModeChange(mode)
                                    },
                                )
                            }
                        }
                        DropdownMenuItem(
                            text = { Text("詳細ドロワー") },
                            onClick = {
                                menuOpen = false
                                onToggleDrawer()
                            },
                        )
                        DropdownMenuItem(
                            text = { Text("ゴミ箱") },
                            onClick = {
                                menuOpen = false
                                onOpenTrash()
                            },
                        )
                        DropdownMenuItem(
                            text = { Text("テーマ切替") },
                            onClick = {
                                menuOpen = false
                                onToggleTheme()
                            },
                        )
                        DropdownMenuItem(
                            text = { Text("設定") },
                            onClick = {
                                menuOpen = false
                                onOpenSettings()
                            },
                        )
                    }
                }
            }
        }
    }
}

@Composable
private fun TopBarButton(glyph: String, description: String, onClick: () -> Unit) {
    val colors = MaterialTheme.colorScheme
    Box(
        modifier = Modifier
            .height(40.dp)
            .widthIn(min = 40.dp)
            .clip(RoundedCornerShape(12.dp))
            .semantics { contentDescription = description }
            .clickable(onClick = onClick)
            .padding(horizontal = 10.dp),
        contentAlignment = Alignment.Center,
    ) {
        Text(
            glyph,
            style = MaterialTheme.typography.labelLarge,
            color = colors.onSurfaceVariant,
        )
    }
}

@Composable
private fun MediumRail(
    onOpenTree: () -> Unit,
    onOpenSearch: () -> Unit,
    onCreateNote: () -> Unit,
    onCreateDrawing: () -> Unit,
    onOpenTrash: () -> Unit,
    onSwitchVault: () -> Unit,
    onOpenSettings: () -> Unit,
) {
    Surface(
        color = MaterialTheme.colorScheme.surfaceContainerLow,
        modifier = Modifier.fillMaxHeight().width(78.dp).testTag("medium-rail"),
    ) {
        Column(
            modifier = Modifier
                .fillMaxHeight()
                .verticalScroll(rememberScrollState())
                .padding(vertical = 8.dp),
            verticalArrangement = Arrangement.spacedBy(4.dp),
            horizontalAlignment = Alignment.CenterHorizontally,
        ) {
            RailButton("☰", "ツリー", onOpenTree)
            RailButton("＋", "検索", onOpenSearch)
            RailButton("M", "新規メモ", onCreateNote)
            RailButton("E", "お絵描き", onCreateDrawing)
            RailButton("⌫", "ゴミ箱", onOpenTrash)
            RailButton("⇄", "Vault", onSwitchVault)
            RailButton("⚙", "設定", onOpenSettings)
        }
    }
}

@Composable
private fun RailButton(glyph: String, label: String, onClick: () -> Unit) {
    val colors = MaterialTheme.colorScheme
    Column(
        modifier = Modifier
            .width(66.dp)
            .clip(RoundedCornerShape(14.dp))
            .clickable(onClick = onClick)
            .padding(vertical = 6.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        Text(glyph, style = MaterialTheme.typography.titleMedium, color = colors.onSurface)
        Text(label, style = MaterialTheme.typography.labelSmall.copy(fontSize = 9.sp), color = colors.onSurfaceVariant)
    }
}

@Composable
private fun CompactBottomBar(
    onOpenTree: () -> Unit,
    onOpenSearch: () -> Unit,
    onCreate: () -> Unit,
) {
    Surface(color = MaterialTheme.colorScheme.surfaceContainer, tonalElevation = 2.dp, modifier = Modifier.testTag("compact-bottom-bar")) {
        Row(
            modifier = Modifier.fillMaxWidth().height(60.dp).padding(horizontal = 12.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.SpaceEvenly,
        ) {
            RailButton("☰", "ツリー", onOpenTree)
            RailButton("＋", "検索", onOpenSearch)
            RailButton("M", "新規", onCreate)
        }
    }
}

@Composable
private fun EmptyWorkspace(
    onCreateNote: () -> Unit,
    onCreateDrawing: () -> Unit,
    onOpenSearch: () -> Unit,
) {
    val colors = MaterialTheme.colorScheme
    Column(
        modifier = Modifier.fillMaxSize().padding(24.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.Center,
    ) {
        Text("Lapis", style = MaterialTheme.typography.headlineLarge, color = colors.primary)
        Spacer(Modifier.height(8.dp))
        Text(
            "左のツリーからメモやお絵描きを選択してください。",
            style = MaterialTheme.typography.bodyMedium,
            color = colors.onSurfaceVariant,
        )
        Spacer(Modifier.height(18.dp))
        Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            ActionButton("＋ 新規メモ", onCreateNote)
            ActionButton("＋ お絵描き", onCreateDrawing)
            ActionButton("＋ 検索", onOpenSearch)
        }
        Spacer(Modifier.height(16.dp))
        Text(
            "Ctrl/Cmd + K: 全体検索　/　本文で行頭・空白後の + を入力: インライン検索",
            style = MaterialTheme.typography.labelSmall,
            color = colors.onSurfaceVariant,
        )
    }
}

@Composable
private fun ActionButton(label: String, onClick: () -> Unit) {
    Surface(
        shape = MaterialTheme.shapes.large,
        color = MaterialTheme.colorScheme.primaryContainer,
        modifier = Modifier.clickable(onClick = onClick),
    ) {
        Text(
            label,
            style = MaterialTheme.typography.labelLarge,
            color = MaterialTheme.colorScheme.onPrimaryContainer,
            modifier = Modifier.padding(horizontal = 16.dp, vertical = 10.dp),
        )
    }
}

@Composable
private fun AssetPreview(node: VaultNode, bytes: ByteArray?) {
    val colors = MaterialTheme.colorScheme
    val bitmap: ImageBitmap? = remember(bytes) { bytes?.let { loadImageBitmap(it) } }
    Column(modifier = Modifier.fillMaxSize()) {
        Surface(color = colors.surfaceContainerLow) {
            Row(
                modifier = Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Text("▣", style = MaterialTheme.typography.titleMedium, color = colors.primary)
                Spacer(Modifier.width(10.dp))
                Column(modifier = Modifier.weight(1f)) {
                    Text(node.name, style = MaterialTheme.typography.titleSmall)
                    Text(
                        "${node.mimeType ?: "application/octet-stream"}  •  ${bytes?.size ?: node.sizeBytes} bytes",
                        style = MaterialTheme.typography.labelSmall,
                        color = colors.onSurfaceVariant,
                    )
                }
            }
        }
        Box(
            modifier = Modifier
                .weight(1f)
                .fillMaxWidth()
                .background(colors.surfaceContainerLowest)
                .padding(20.dp),
            contentAlignment = Alignment.Center,
        ) {
            if (bitmap != null) {
                BoxWithConstraints(modifier = Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
                    val ratio = bitmap.width.toFloat() / bitmap.height.coerceAtLeast(1).toFloat()
                    val maxW = maxWidth
                    val maxH = maxHeight
                    val width = minOf(maxW, maxH * ratio)
                    Image(
                        bitmap = bitmap,
                        contentDescription = node.name,
                        contentScale = ContentScale.Fit,
                        modifier = Modifier
                            .size(width = width, height = width / ratio.coerceAtLeast(0.01f))
                            .clip(MaterialTheme.shapes.medium),
                    )
                }
            } else {
                Surface(
                    shape = MaterialTheme.shapes.large,
                    color = colors.surfaceContainerLow,
                ) {
                    Column(
                        modifier = Modifier.padding(28.dp),
                        horizontalAlignment = Alignment.CenterHorizontally,
                        verticalArrangement = Arrangement.spacedBy(8.dp),
                    ) {
                        Text("▣", style = MaterialTheme.typography.headlineMedium, color = colors.primary)
                        Text(node.name, style = MaterialTheme.typography.titleMedium)
                        Text(
                            "この形式のプレビューは未対応です。画像（PNG / JPG / WebP / GIF / SVG）は表示できます。",
                            style = MaterialTheme.typography.bodySmall,
                            color = colors.onSurfaceVariant,
                        )
                    }
                }
            }
        }
    }
}

@Composable
private fun RightDrawerContent(
    vaultName: String,
    node: VaultNode?,
    text: String,
    treeCount: Int,
    onClose: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val colors = MaterialTheme.colorScheme
    Column(
        modifier = modifier
            .verticalScroll(rememberScrollState())
            .padding(16.dp),
        verticalArrangement = Arrangement.spacedBy(14.dp),
    ) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text("詳細", style = MaterialTheme.typography.titleLarge, modifier = Modifier.weight(1f))
            TextButton(onClick = onClose) { Text("×") }
        }
        Surface(shape = MaterialTheme.shapes.large, color = colors.surfaceContainerLowest) {
            Column(
                modifier = Modifier.fillMaxWidth().padding(14.dp),
                verticalArrangement = Arrangement.spacedBy(6.dp),
            ) {
                Text("メタデータ", style = MaterialTheme.typography.titleSmall)
                if (node == null) {
                    Text("ファイルが選択されていません", style = MaterialTheme.typography.bodySmall, color = colors.onSurfaceVariant)
                } else {
                    MetaRow("Vault", vaultName)
                    MetaRow("名前", node.name)
                    MetaRow("パス", node.path)
                    MetaRow("種別", node.type.name)
                    MetaRow("サイズ", "${node.sizeBytes} bytes")
                    MetaRow("更新", node.lastModified.toString())
                }
            }
        }
        if (node?.type == NodeType.MD) {
            val fm = remember(text) { MarkdownFrontMatter.parse(text) }
            Surface(shape = MaterialTheme.shapes.large, color = colors.surfaceContainerLowest) {
                Column(
                    modifier = Modifier.fillMaxWidth().padding(14.dp),
                    verticalArrangement = Arrangement.spacedBy(6.dp),
                ) {
                    Text("フロントマター", style = MaterialTheme.typography.titleSmall)
                    if (!fm.present) {
                        Text("なし（未設定ファイルはそのまま保存されます）", style = MaterialTheme.typography.bodySmall, color = colors.onSurfaceVariant)
                    } else {
                        MetaRow("title", fm.title ?: "（未設定）")
                        MetaRow("tags", fm.tags.joinToString(", ").ifBlank { "（未設定）" })
                    }
                }
            }
        }
        Surface(shape = MaterialTheme.shapes.large, color = colors.surfaceContainerLowest) {
            Column(
                modifier = Modifier.fillMaxWidth().padding(14.dp),
                verticalArrangement = Arrangement.spacedBy(6.dp),
            ) {
                Text("プレゼンス", style = MaterialTheme.typography.titleSmall)
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    Box(Modifier.size(10.dp).clip(RoundedCornerShape(5.dp)).background(Color(0xFF2F9E44)))
                    Text("ローカル（あなた）", style = MaterialTheme.typography.bodySmall)
                }
                Text(
                    "共有・履歴・AI Agent プレゼンスは Phase 2〜3 で追加されます。Vault 内ファイル数: $treeCount",
                    style = MaterialTheme.typography.labelSmall,
                    color = colors.onSurfaceVariant,
                )
            }
        }
    }
}

@Composable
private fun MetaRow(label: String, value: String) {
    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        Text(
            label,
            style = MaterialTheme.typography.labelSmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            modifier = Modifier.width(64.dp),
        )
        Text(
            value,
            style = MaterialTheme.typography.bodySmall,
            color = MaterialTheme.colorScheme.onSurface,
            modifier = Modifier.weight(1f),
        )
    }
}

@Composable
private fun TrashDialog(
    entries: List<TrashEntry>,
    confirmDeleteId: String?,
    onConfirmDeleteChange: (String?) -> Unit,
    onRestore: (TrashEntry) -> Unit,
    onDeletePermanently: (TrashEntry) -> Unit,
    onDismiss: () -> Unit,
) {
    val colors = MaterialTheme.colorScheme
    Dialog(
        onDismissRequest = onDismiss,
        properties = DialogProperties(usePlatformDefaultWidth = false),
    ) {
        Box(Modifier.fillMaxSize().padding(20.dp), contentAlignment = Alignment.Center) {
            Surface(
                modifier = Modifier.widthIn(max = 620.dp).fillMaxWidth().heightIn(max = 600.dp),
                shape = MaterialTheme.shapes.extraLarge,
                color = colors.surfaceContainerLowest,
                tonalElevation = 4.dp,
                shadowElevation = 10.dp,
            ) {
                Column(modifier = Modifier.padding(18.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Text("ゴミ箱", style = MaterialTheme.typography.titleLarge, modifier = Modifier.weight(1f))
                        TextButton(onClick = onDismiss) { Text("閉じる") }
                    }
                    Text(
                        "削除したファイルは Vault 内 .lapis/trash/ に退避されています。",
                        style = MaterialTheme.typography.labelSmall,
                        color = colors.onSurfaceVariant,
                    )
                    if (entries.isEmpty()) {
                        Text(
                            "ゴミ箱は空です。",
                            style = MaterialTheme.typography.bodyMedium,
                            color = colors.onSurfaceVariant,
                            modifier = Modifier.padding(vertical = 24.dp),
                        )
                    } else {
                        Column(
                            modifier = Modifier.verticalScroll(rememberScrollState()),
                            verticalArrangement = Arrangement.spacedBy(8.dp),
                        ) {
                            for (entry in entries) {
                                Surface(
                                    shape = MaterialTheme.shapes.large,
                                    color = colors.surfaceContainerLow,
                                ) {
                                    Column(
                                        modifier = Modifier.fillMaxWidth().padding(12.dp),
                                        verticalArrangement = Arrangement.spacedBy(6.dp),
                                    ) {
                                        Row(verticalAlignment = Alignment.CenterVertically) {
                                            Column(modifier = Modifier.weight(1f)) {
                                                Text(entry.name, style = MaterialTheme.typography.titleSmall)
                                                Text(
                                                    "${entry.originalPath}  (${entry.type.name})",
                                                    style = MaterialTheme.typography.labelSmall,
                                                    color = colors.onSurfaceVariant,
                                                )
                                            }
                                            TextButton(onClick = { onRestore(entry) }) { Text("復元") }
                                            if (confirmDeleteId == entry.id) {
                                                TextButton(onClick = { onDeletePermanently(entry) }) { Text("完全に削除する") }
                                                TextButton(onClick = { onConfirmDeleteChange(null) }) { Text("やめる") }
                                            } else {
                                                TextButton(onClick = { onConfirmDeleteChange(entry.id) }) { Text("完全削除") }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
