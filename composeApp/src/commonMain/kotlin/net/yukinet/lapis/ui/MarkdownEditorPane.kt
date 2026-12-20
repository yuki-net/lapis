package net.yukinet.lapis.ui

import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.VerticalDivider
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.launch
import net.yukinet.lapis.markdown.MarkdownPreview
import net.yukinet.lapis.platform.PickedFile
import net.yukinet.lapis.platform.platformFileDropTarget
import net.yukinet.lapis.platform.rememberClipboardImageReader
import net.yukinet.lapis.platform.rememberFilePickerLauncher
import net.yukinet.lapis.shared.markdown.MarkdownFrontMatter
import net.yukinet.lapis.shared.markdown.MarkdownLinks
import net.yukinet.lapis.shared.model.AssetRef
import net.yukinet.lapis.shared.model.LinkFormat
import net.yukinet.lapis.shared.model.NodeType
import net.yukinet.lapis.shared.model.SearchFilter
import net.yukinet.lapis.shared.model.SearchHit
import net.yukinet.lapis.shared.model.VaultNode
import net.yukinet.lapis.shared.search.InlineSearchTrigger
import net.yukinet.lapis.shared.search.InlineSearchTriggerState

enum class MarkdownMode(val label: String) {
    EDIT("編集"),
    SPLIT("分割"),
    PREVIEW("プレビュー"),
}

@Composable
fun MarkdownEditorPane(
    initialText: String,
    currentNotePath: String,
    nodes: List<VaultNode>,
    linkFormat: LinkFormat,
    mode: MarkdownMode,
    dirty: Boolean,
    onTextChange: (String) -> Unit,
    onSearch: (String, SearchFilter) -> List<SearchHit>,
    onSaveAsset: suspend (String, ByteArray) -> AssetRef?,
    onLoadAsset: suspend (String) -> ByteArray?,
    onOpenNode: (String) -> Unit,
    onError: (String) -> Unit,
    modifier: Modifier = Modifier,
) {
    val colors = MaterialTheme.colorScheme
    val scope = rememberCoroutineScope()
    val focusRequester = remember { FocusRequester() }
    val editorScroll = rememberScrollState()
    var fieldValue by remember { mutableStateOf(TextFieldValue(initialText)) }
    // Push external text changes (e.g. realtime remote edits) into the field.
    // While the user types, onTextChange keeps initialText == fieldValue.text,
    // so this effect no-ops and never disturbs the cursor mid-edit.
    LaunchedEffect(initialText) {
        if (initialText != fieldValue.text) {
            fieldValue = TextFieldValue(initialText)
        }
    }
    var inlineState by remember { mutableStateOf<InlineSearchTriggerState?>(null) }
    var inlineFilter by remember { mutableStateOf(SearchFilter.ALL) }
    var statusMessage by remember { mutableStateOf<String?>(null) }

    val frontMatter = remember(fieldValue.text) { MarkdownFrontMatter.parse(fieldValue.text) }
    val inlineResults = remember(inlineState?.query, inlineFilter, nodes) {
        val state = inlineState
        if (state == null) emptyList() else onSearch(state.query, inlineFilter)
            .filter { it.nodeId != currentNotePath }
            .take(8)
    }

    fun insertAtCursor(snippet: String) {
        val start = fieldValue.selection.min
        val end = fieldValue.selection.max
        val text = fieldValue.text
        val newText = text.substring(0, start) + snippet + text.substring(end)
        fieldValue = TextFieldValue(newText, selection = TextRange(start + snippet.length))
        onTextChange(newText)
        inlineState = null
    }

    fun insertSearchHit(hit: SearchHit) {
        val state = inlineState ?: return
        val link = MarkdownLinks.formatLink(hit.nodeId, currentNotePath, linkFormat, hit.type)
        val (newText, cursor) = InlineSearchTrigger.applySelection(fieldValue.text, state, link)
        fieldValue = TextFieldValue(newText, selection = TextRange(cursor))
        onTextChange(newText)
        inlineState = null
    }

    fun insertPickedFile(picked: PickedFile) {
        scope.launch {
            val asset = onSaveAsset(picked.name, picked.bytes)
            if (asset == null) {
                statusMessage = "添付ファイルを保存できませんでした"
                return@launch
            }
            val link = MarkdownLinks.formatLink(
                targetPath = asset.path,
                fromNotePath = currentNotePath,
                format = linkFormat,
                nodeType = NodeType.ASSET,
            )
            insertAtCursor(link)
            statusMessage = "${asset.name} を assets/ に保存しました"
        }
    }

    val filePicker = rememberFilePickerLauncher { picked ->
        if (picked != null) insertPickedFile(picked)
    }
    val clipboardReader = rememberClipboardImageReader()

    LaunchedEffect(Unit) {
        runCatching { focusRequester.requestFocus() }
    }

    val dropModifier = Modifier.platformFileDropTarget { files ->
        files.forEach { pick -> insertPickedFile(pick) }
    }

    Column(modifier = modifier.fillMaxSize().then(dropModifier)) {
        Surface(color = colors.surfaceContainerLow) {
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .padding(horizontal = 12.dp, vertical = 4.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(4.dp),
            ) {
                TextButton(onClick = { filePicker.launch() }) { Text("画像・添付を追加") }
                TextButton(onClick = {
                    val picked = clipboardReader()
                    if (picked != null) {
                        insertPickedFile(picked)
                    } else {
                        statusMessage = "クリップボードに画像がありません"
                    }
                }) { Text("クリップボードから貼り付け") }
                if (frontMatter.present) {
                    Surface(
                        shape = MaterialTheme.shapes.small,
                        color = colors.primaryContainer,
                    ) {
                        Text(
                            "YAML 保持" + (frontMatter.title?.let { ": $it" } ?: ""),
                            style = MaterialTheme.typography.labelSmall,
                            color = colors.onPrimaryContainer,
                            modifier = Modifier.padding(horizontal = 8.dp, vertical = 4.dp),
                        )
                    }
                }
                Spacer(Modifier.weight(1f))
                Text(
                    if (dirty) "未保存" else "保存済み",
                    style = MaterialTheme.typography.labelSmall,
                    color = if (dirty) colors.tertiary else colors.onSurfaceVariant,
                )
            }
        }
        val status = statusMessage
        if (status != null) {
            Surface(color = colors.surfaceContainer, modifier = Modifier.fillMaxWidth()) {
                Row(
                    modifier = Modifier.padding(horizontal = 16.dp, vertical = 6.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Text(status, style = MaterialTheme.typography.labelSmall, modifier = Modifier.weight(1f))
                    TextButton(onClick = { statusMessage = null }) { Text("×") }
                }
            }
        }
        Row(modifier = Modifier.weight(1f).fillMaxWidth()) {
            if (mode != MarkdownMode.PREVIEW) {
                Box(modifier = Modifier.weight(1f).fillMaxSize()) {
                    Box(
                        modifier = Modifier
                            .fillMaxSize()
                            .testTag("markdown-editor-surface")
                            .verticalScroll(editorScroll)
                            .onPreviewKeyEvent { event ->
                                if (event.type != KeyEventType.KeyDown) return@onPreviewKeyEvent false
                                val state = inlineState
                                when {
                                    event.key == Key.Escape && state != null -> {
                                        inlineState = null
                                        true
                                    }
                                    (event.key == Key.Enter || event.key == Key.Tab) &&
                                        state != null && inlineResults.isNotEmpty() -> {
                                        insertSearchHit(inlineResults.first())
                                        true
                                    }
                                    else -> false
                                }
                            },
                    ) {
                        BasicTextField(
                            value = fieldValue,
                            onValueChange = { newValue ->
                                val textChanged = newValue.text != fieldValue.text
                                val oldTrigger = inlineState
                                fieldValue = newValue
                                if (textChanged) {
                                    onTextChange(newValue.text)
                                    if (newValue.selection.collapsed) {
                                        val trigger = InlineSearchTrigger.evaluate(
                                            newValue.text,
                                            newValue.selection.end,
                                        )
                                        if (trigger.active) {
                                            if (oldTrigger == null || oldTrigger.triggerIndex != trigger.triggerIndex) {
                                                inlineFilter = SearchFilter.ALL
                                            }
                                            inlineState = trigger
                                        } else {
                                            inlineState = null
                                        }
                                    } else {
                                        inlineState = null
                                    }
                                }
                            },
                            modifier = Modifier
                                .fillMaxWidth()
                                .padding(horizontal = 24.dp, vertical = 20.dp)
                                .focusRequester(focusRequester)
                                .testTag("markdown-editor"),
                            textStyle = TextStyle(
                                fontSize = 15.sp,
                                lineHeight = 24.sp,
                                color = colors.onSurface,
                            ),
                            cursorBrush = SolidColor(colors.primary),
                            decorationBox = { innerTextField ->
                                Box {
                                    if (fieldValue.text.isEmpty()) {
                                        Text(
                                            "Markdown を入力…  （行頭・空白後に + でインライン検索、Ctrl/Cmd + K で全体検索）",
                                            style = MaterialTheme.typography.bodyMedium,
                                            color = colors.onSurfaceVariant.copy(alpha = 0.7f),
                                        )
                                    }
                                    innerTextField()
                                }
                            },
                        )
                    }
                    val state = inlineState
                    if (state != null) {
                        InlineSearchPanel(
                            query = state.query,
                            filter = inlineFilter,
                            onFilterChange = { inlineFilter = it },
                            results = inlineResults,
                            onSelect = { insertSearchHit(it) },
                            onClose = { inlineState = null },
                            modifier = Modifier
                                .align(Alignment.BottomCenter)
                                .padding(12.dp),
                        )
                    }
                }
            }
            if (mode == MarkdownMode.SPLIT) {
                VerticalDivider(color = colors.outlineVariant)
            }
            if (mode != MarkdownMode.EDIT) {
                MarkdownPreview(
                    markdown = fieldValue.text,
                    currentNotePath = currentNotePath,
                    nodes = nodes,
                    onLinkClick = { target ->
                        val knownPaths = nodes.map { it.path }.toSet()
                        val resolved = MarkdownLinks.resolveTarget(target, currentNotePath, knownPaths)
                        if (resolved != null) {
                            onOpenNode(resolved)
                        } else {
                            onError("リンク先が見つかりません: $target")
                        }
                    },
                    onResolveAsset = onLoadAsset,
                    modifier = Modifier.weight(1f).fillMaxSize(),
                )
            }
        }
    }
}

@Composable
private fun InlineSearchPanel(
    query: String,
    filter: SearchFilter,
    onFilterChange: (SearchFilter) -> Unit,
    results: List<SearchHit>,
    onSelect: (SearchHit) -> Unit,
    onClose: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val colors = MaterialTheme.colorScheme
    Surface(
        modifier = modifier.widthIn(max = 520.dp).fillMaxWidth(),
        shape = MaterialTheme.shapes.large,
        color = colors.surfaceContainerHigh,
        tonalElevation = 3.dp,
        shadowElevation = 8.dp,
    ) {
        Column(
            modifier = Modifier.padding(12.dp),
            verticalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            Row(
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(6.dp),
            ) {
                Text(
                    "+${query.ifBlank { "…" }}",
                    style = MaterialTheme.typography.titleSmall,
                    color = colors.primary,
                    modifier = Modifier.widthIn(min = 40.dp),
                )
                Row(
                    modifier = Modifier.horizontalScroll(rememberScrollState()),
                    horizontalArrangement = Arrangement.spacedBy(6.dp),
                ) {
                    for (item in SearchFilter.entries) {
                        val selected = filter == item
                        Surface(
                            shape = MaterialTheme.shapes.small,
                            color = if (selected) colors.primaryContainer else colors.surfaceContainerLowest,
                            modifier = Modifier.clickable { onFilterChange(item) },
                        ) {
                            Text(
                                item.label,
                                style = MaterialTheme.typography.labelSmall,
                                color = if (selected) colors.onPrimaryContainer else colors.onSurfaceVariant,
                                modifier = Modifier.padding(horizontal = 8.dp, vertical = 4.dp),
                            )
                        }
                    }
                }
                Spacer(Modifier.weight(1f))
                Text(
                    "Esc",
                    style = MaterialTheme.typography.labelSmall,
                    color = colors.onSurfaceVariant,
                    modifier = Modifier.clickable(onClick = onClose).padding(4.dp),
                )
            }
            if (results.isEmpty()) {
                Text(
                    "候補が見つかりません",
                    style = MaterialTheme.typography.bodySmall,
                    color = colors.onSurfaceVariant,
                    modifier = Modifier.padding(8.dp),
                )
            } else {
                Column(
                    modifier = Modifier.heightIn(max = 230.dp).verticalScroll(rememberScrollState()),
                    verticalArrangement = Arrangement.spacedBy(2.dp),
                ) {
                    for (hit in results) {
                        Row(
                            modifier = Modifier
                                .fillMaxWidth()
                                .testTag("inline-result:${hit.nodeId}")
                                .clickable { onSelect(hit) }
                                .padding(horizontal = 8.dp, vertical = 8.dp),
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(10.dp),
                        ) {
                            Surface(
                                shape = MaterialTheme.shapes.small,
                                color = colors.surfaceContainerHighest,
                            ) {
                                Text(
                                    typeGlyph(hit.type),
                                    style = MaterialTheme.typography.labelSmall,
                                    color = colors.onSurfaceVariant,
                                    modifier = Modifier.padding(horizontal = 6.dp, vertical = 3.dp),
                                )
                            }
                            Column(modifier = Modifier.weight(1f)) {
                                Text(hit.name, style = MaterialTheme.typography.titleSmall, color = colors.onSurface)
                                Text(
                                    hit.path,
                                    style = MaterialTheme.typography.labelSmall,
                                    color = colors.onSurfaceVariant,
                                )
                            }
                        }
                    }
                }
            }
        }
    }
}

private fun typeGlyph(type: NodeType): String = when (type) {
    NodeType.FOLDER -> "DIR"
    NodeType.MD -> "MD"
    NodeType.EXCALIDRAW -> "EX"
    NodeType.ASSET -> "IMG"
}
