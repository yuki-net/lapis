package net.yukinet.lapis.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import net.yukinet.lapis.shared.model.NodeType
import net.yukinet.lapis.shared.model.VaultKind
import net.yukinet.lapis.shared.model.VaultNode

@Composable
fun SidebarContent(
    vaultName: String,
    vaultKind: VaultKind,
    tree: List<VaultNode>,
    trashCount: Int,
    selectedNodeId: String?,
    expandedFolders: Set<String>,
    onToggleFolder: (String) -> Unit,
    onSelectNode: (String) -> Unit,
    onOpenSearch: () -> Unit,
    onCreateNode: (NodeType) -> Unit,
    onRename: (VaultNode) -> Unit,
    onTrash: (VaultNode) -> Unit,
    onOpenTrash: () -> Unit,
    onSwitchVault: () -> Unit,
    onOpenSettings: () -> Unit,
    modifier: Modifier = Modifier,
    testTag: String = "sidebar",
) {
    val colors = MaterialTheme.colorScheme
    val childrenByParent = remember(tree) { tree.groupBy { it.parentId } }
    Column(modifier = modifier.fillMaxHeight().testTag(testTag)) {
        Column(
            modifier = Modifier.padding(horizontal = 14.dp, vertical = 14.dp),
            verticalArrangement = Arrangement.spacedBy(4.dp),
        ) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Column(modifier = Modifier.weight(1f)) {
                    Text(
                        vaultName,
                        style = MaterialTheme.typography.titleMedium,
                        fontWeight = FontWeight.SemiBold,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                    Text(
                        if (vaultKind == VaultKind.LOCAL) "Local Vault" else "Remote Vault",
                        style = MaterialTheme.typography.labelSmall,
                        color = colors.primary,
                    )
                }
                Surface(
                    shape = RoundedCornerShape(999.dp),
                    color = colors.primaryContainer,
                ) {
                    Text(
                        if (vaultKind == VaultKind.LOCAL) "Local" else "Remote",
                        style = MaterialTheme.typography.labelSmall,
                        color = colors.onPrimaryContainer,
                        modifier = Modifier.padding(horizontal = 8.dp, vertical = 2.dp),
                    )
                }
            }
            Spacer(Modifier.height(6.dp))
            SidebarButton(
                label = "＋ 検索",
                hint = "Ctrl/Cmd K",
                prominent = true,
                onClick = onOpenSearch,
            )
            Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                SidebarButton(
                    label = "＋ 新規メモ",
                    modifier = Modifier.weight(1f),
                    onClick = { onCreateNode(NodeType.MD) },
                )
                SidebarButton(
                    label = "＋ お絵描き",
                    modifier = Modifier.weight(1f),
                    onClick = { onCreateNode(NodeType.EXCALIDRAW) },
                )
            }
            SidebarButton(
                label = "＋ 新規フォルダ",
                onClick = { onCreateNode(NodeType.FOLDER) },
            )
        }
        HorizontalDivider(color = colors.outlineVariant)
        Column(
            modifier = Modifier
                .weight(1f)
                .fillMaxWidth()
                .verticalScroll(rememberScrollState())
                .padding(horizontal = 8.dp, vertical = 8.dp),
        ) {
            if (tree.isEmpty()) {
                Text(
                    "まだファイルがありません。\n新規メモやお絵描きを作成できます。",
                    style = MaterialTheme.typography.bodySmall,
                    color = colors.onSurfaceVariant,
                    modifier = Modifier.padding(12.dp),
                )
            } else {
                TreeBranch(
                    childrenByParent = childrenByParent,
                    parentId = null,
                    depth = 0,
                    selectedNodeId = selectedNodeId,
                    expandedFolders = expandedFolders,
                    onToggleFolder = onToggleFolder,
                    onSelectNode = onSelectNode,
                    onRename = onRename,
                    onTrash = onTrash,
                )
            }
        }
        HorizontalDivider(color = colors.outlineVariant)
        Column(
            modifier = Modifier.padding(horizontal = 14.dp, vertical = 10.dp),
            verticalArrangement = Arrangement.spacedBy(4.dp),
        ) {
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.spacedBy(6.dp),
            ) {
                SidebarButton(
                    label = "ゴミ箱 ($trashCount)",
                    modifier = Modifier.weight(1f),
                    onClick = onOpenTrash,
                )
                SidebarButton(
                    label = "Vault 切替",
                    modifier = Modifier.weight(1f),
                    onClick = onSwitchVault,
                )
            }
            SidebarButton(label = "設定", onClick = onOpenSettings)
        }
    }
}

@Composable
private fun TreeBranch(
    childrenByParent: Map<String?, List<VaultNode>>,
    parentId: String?,
    depth: Int,
    selectedNodeId: String?,
    expandedFolders: Set<String>,
    onToggleFolder: (String) -> Unit,
    onSelectNode: (String) -> Unit,
    onRename: (VaultNode) -> Unit,
    onTrash: (VaultNode) -> Unit,
) {
    val children = childrenByParent[parentId].orEmpty()
    for (node in children) {
        TreeRow(
            node = node,
            depth = depth,
            selected = selectedNodeId == node.id,
            expanded = node.id in expandedFolders,
            onToggleFolder = onToggleFolder,
            onSelectNode = onSelectNode,
            onRename = onRename,
            onTrash = onTrash,
        )
        if (node.isDirectory && node.id in expandedFolders) {
            TreeBranch(
                childrenByParent = childrenByParent,
                parentId = node.id,
                depth = depth + 1,
                selectedNodeId = selectedNodeId,
                expandedFolders = expandedFolders,
                onToggleFolder = onToggleFolder,
                onSelectNode = onSelectNode,
                onRename = onRename,
                onTrash = onTrash,
            )
        }
    }
}

@Composable
private fun TreeRow(
    node: VaultNode,
    depth: Int,
    selected: Boolean,
    expanded: Boolean,
    onToggleFolder: (String) -> Unit,
    onSelectNode: (String) -> Unit,
    onRename: (VaultNode) -> Unit,
    onTrash: (VaultNode) -> Unit,
) {
    val colors = MaterialTheme.colorScheme
    var menuOpen by remember(node.id) { mutableStateOf(false) }
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .padding(start = (depth * 14).dp, bottom = 2.dp)
            .clip(RoundedCornerShape(10.dp))
            .background(if (selected) colors.primaryContainer else androidx.compose.ui.graphics.Color.Transparent)
            .testTag("node-row:${node.path}")
            .clickable {
                if (node.isDirectory) onToggleFolder(node.id) else onSelectNode(node.id)
            }
            .padding(start = 6.dp, top = 5.dp, bottom = 5.dp, end = 2.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(
            text = when {
                node.isDirectory -> if (expanded) "▾" else "▸"
                else -> fileGlyph(node.type)
            },
            style = MaterialTheme.typography.labelMedium,
            color = if (selected) colors.onPrimaryContainer else colors.onSurfaceVariant,
            modifier = Modifier.width(20.dp),
        )
        Text(
            node.name,
            style = MaterialTheme.typography.bodySmall,
            color = if (selected) colors.onPrimaryContainer else colors.onSurface,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
            modifier = Modifier.weight(1f),
        )
        Box {
            Text(
                "⋯",
                style = MaterialTheme.typography.labelMedium,
                color = if (selected) colors.onPrimaryContainer else colors.onSurfaceVariant,
                modifier = Modifier
                    .clip(RoundedCornerShape(6.dp))
                    .testTag("node-menu:${node.path}")
                    .clickable { menuOpen = true }
                    .padding(horizontal = 6.dp, vertical = 3.dp),
            )
            DropdownMenu(expanded = menuOpen, onDismissRequest = { menuOpen = false }) {
                DropdownMenuItem(
                    text = { Text("リネーム / 移動") },
                    onClick = {
                        menuOpen = false
                        onRename(node)
                    },
                )
                DropdownMenuItem(
                    text = { Text("ゴミ箱へ移動") },
                    onClick = {
                        menuOpen = false
                        onTrash(node)
                    },
                )
            }
        }
    }
}

@Composable
private fun SidebarButton(
    label: String,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    hint: String? = null,
    prominent: Boolean = false,
) {
    val colors = MaterialTheme.colorScheme
    Surface(
        shape = MaterialTheme.shapes.small,
        color = if (prominent) colors.primaryContainer else colors.surfaceContainerLowest,
        modifier = modifier.clickable(onClick = onClick),
    ) {
        Row(
            modifier = Modifier.padding(horizontal = 10.dp, vertical = 8.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text(
                label,
                style = MaterialTheme.typography.labelMedium,
                color = if (prominent) colors.onPrimaryContainer else colors.onSurface,
                modifier = Modifier.weight(1f),
                maxLines = 1,
            )
            if (hint != null) {
                Text(
                    hint,
                    style = MaterialTheme.typography.labelSmall,
                    color = if (prominent) colors.onPrimaryContainer.copy(alpha = 0.7f) else colors.onSurfaceVariant,
                )
            }
        }
    }
}

private fun fileGlyph(type: NodeType): String = when (type) {
    NodeType.FOLDER -> "▤"
    NodeType.MD -> "M"
    NodeType.EXCALIDRAW -> "E"
    NodeType.ASSET -> "▣"
}
