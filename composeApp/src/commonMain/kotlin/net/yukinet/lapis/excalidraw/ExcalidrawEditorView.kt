package net.yukinet.lapis.excalidraw

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.rotate
import androidx.compose.ui.graphics.drawscope.withTransform
import androidx.compose.ui.input.pointer.PointerEventType
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.drawText
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.serialization.json.JsonPrimitive
import net.yukinet.lapis.shared.excalidraw.ExcalidrawDocument
import net.yukinet.lapis.shared.excalidraw.ExcalidrawElement
import net.yukinet.lapis.shared.excalidraw.ExcalidrawPoint
import kotlin.math.abs
import kotlin.math.atan2
import kotlin.math.cos
import kotlin.math.max
import kotlin.math.min
import kotlin.math.sin
import kotlin.math.sqrt

enum class ExcalidrawTool(val glyph: String, val label: String) {
    SELECT("↖", "選択"),
    PEN("✎\uFE0E", "ペン"),
    RECT("▭", "矩形"),
    ELLIPSE("○", "楕円"),
    DIAMOND("◇", "ひし形"),
    LINE("／", "線"),
    ARROW("→", "矢印"),
    TEXT("T", "文字"),
    ERASER("⌫", "消しゴム"),
    PAN("✋\uFE0E", "パン"),
}

private data class ActiveGesture(
    val type: GestureType,
    val startWorld: Offset,
    val startPan: Offset = Offset.Zero,
    val elementId: String? = null,
    val originalX: Float = 0f,
    val originalY: Float = 0f,
)

private enum class GestureType { PAN, MOVE, PEN, SHAPE, LINE, ERASER, TEXT, NONE }

@Composable
fun ExcalidrawEditorView(
    initialText: String,
    onChange: (String) -> Unit,
    modifier: Modifier = Modifier,
) {
    val colors = MaterialTheme.colorScheme
    val density = LocalDensity.current.density
    val textMeasurer = rememberTextMeasurer()

    val initialDoc = remember(initialText) { ExcalidrawDocument.parseOrEmpty(initialText) }
    var doc by remember(initialText) { mutableStateOf(initialDoc) }
    var undoStack by remember { mutableStateOf<List<ExcalidrawDocument>>(emptyList()) }
    var redoStack by remember { mutableStateOf<List<ExcalidrawDocument>>(emptyList()) }
    var tool by remember { mutableStateOf(ExcalidrawTool.SELECT) }
    var selectedId by remember { mutableStateOf<String?>(null) }
    var strokeColor by remember { mutableStateOf("#1e1e1e") }
    var backgroundColor by remember { mutableStateOf("transparent") }
    var strokeWidth by remember { mutableStateOf(2f) }
    var zoom by remember { mutableStateOf(1f) }
    var pan by remember { mutableStateOf(Offset.Zero) }
    var dragOffset by remember { mutableStateOf(Offset.Zero) }
    var liveStart by remember { mutableStateOf<Offset?>(null) }
    var liveCurrent by remember { mutableStateOf<Offset?>(null) }
    var livePoints by remember { mutableStateOf<List<Offset>>(emptyList()) }
    var activeGesture by remember { mutableStateOf<ActiveGesture?>(null) }
    var textDialogPosition by remember { mutableStateOf<Offset?>(null) }

    val zoomState = rememberUpdatedState(zoom)
    val panState = rememberUpdatedState(pan)
    val docState = rememberUpdatedState(doc)
    val onChangeState = rememberUpdatedState(onChange)
    val selectedState = rememberUpdatedState(selectedId)

    fun commit(newDoc: ExcalidrawDocument, recordUndo: Boolean = true) {
        if (newDoc === doc) return
        if (recordUndo) {
            undoStack = (undoStack + doc).takeLast(100)
            redoStack = emptyList()
        }
        doc = newDoc
        onChangeState.value(newDoc.serialize())
    }

    fun undo() {
        val previous = undoStack.lastOrNull() ?: return
        redoStack = redoStack + doc
        undoStack = undoStack.dropLast(1)
        doc = previous
        onChangeState.value(previous.serialize())
    }

    fun redo() {
        val next = redoStack.lastOrNull() ?: return
        undoStack = undoStack + doc
        redoStack = redoStack.dropLast(1)
        doc = next
        onChangeState.value(next.serialize())
    }

    fun applyStrokeColor(color: String) {
        strokeColor = color
        val id = selectedId
        if (id != null && doc.elementById(id) != null) {
            commit(doc.updateStyle(id, strokeColor = color))
        }
    }

    fun applyBackgroundColor(color: String) {
        backgroundColor = color
        val id = selectedId
        if (id != null && doc.elementById(id) != null) {
            commit(doc.updateStyle(id, backgroundColor = color))
        }
    }

    fun applyStrokeWidth(width: Float) {
        strokeWidth = width
        val id = selectedId
        if (id != null && doc.elementById(id) != null) {
            commit(doc.updateStyle(id, strokeWidth = width))
        }
    }

    val viewBackground = remember(doc) {
        val raw = (doc.appState["viewBackgroundColor"] as? JsonPrimitive)?.content
        parseHexColor(raw) ?: colors.surfaceContainerLowest
    }

    Box(modifier = modifier.background(viewBackground)) {
        Canvas(
            modifier = Modifier
                .fillMaxSize()
                .testTag("excalidraw-canvas")
                .semantics { contentDescription = "Excalidraw キャンバス" }
                .pointerInput(tool, doc, selectedId, zoom, strokeColor, backgroundColor, strokeWidth) {
                    awaitEachGesture {
                        val down = awaitFirstDown(requireUnconsumed = false)
                        down.consume()
                        val startScreen = down.position
                        val currentZoom = zoomState.value
                        val startPan = panState.value
                        val startWorld = screenToWorld(startScreen, density, startPan, currentZoom)

                        fun toWorld(position: Offset): Offset =
                            screenToWorld(position, density, startPan, currentZoom)

                        when (tool) {
                            ExcalidrawTool.SELECT -> {
                                val hit = hitTest(docState.value, startWorld, currentZoom)
                                selectedId = hit?.id
                                if (hit == null) {
                                    activeGesture = null
                                    return@awaitEachGesture
                                }
                                activeGesture = ActiveGesture(
                                    type = GestureType.MOVE,
                                    startWorld = startWorld,
                                    elementId = hit.id,
                                    originalX = hit.x,
                                    originalY = hit.y,
                                )
                                while (true) {
                                    val event = awaitPointerEvent()
                                    val change = event.changes.firstOrNull { it.id == down.id } ?: break
                                    if (!change.pressed) break
                                    val world = toWorld(change.position)
                                    dragOffset = world - startWorld
                                    change.consume()
                                }
                                val id = activeGesture?.elementId
                                val offset = dragOffset
                                activeGesture = null
                                dragOffset = Offset.Zero
                                if (id != null && offset != Offset.Zero) {
                                    val element = docState.value.elementById(id)
                                    if (element != null) {
                                        commit(
                                            docState.value.moveElement(
                                                id,
                                                element.x + offset.x,
                                                element.y + offset.y,
                                            ),
                                        )
                                    }
                                }
                            }

                            ExcalidrawTool.PAN -> {
                                activeGesture = ActiveGesture(
                                    type = GestureType.PAN,
                                    startWorld = startWorld,
                                    startPan = startPan,
                                )
                                while (true) {
                                    val event = awaitPointerEvent()
                                    val change = event.changes.firstOrNull { it.id == down.id } ?: break
                                    if (!change.pressed) break
                                    val deltaPx = change.position - startScreen
                                    pan = startPan + Offset(deltaPx.x / density, deltaPx.y / density)
                                    change.consume()
                                }
                                activeGesture = null
                            }

                            ExcalidrawTool.TEXT -> {
                                textDialogPosition = startWorld
                                selectedId = null
                            }

                            ExcalidrawTool.ERASER -> {
                                val erased = LinkedHashSet<String>()
                                hitTest(docState.value, startWorld, currentZoom)?.let { erased.add(it.id) }
                                while (true) {
                                    val event = awaitPointerEvent()
                                    val change = event.changes.firstOrNull { it.id == down.id } ?: break
                                    if (!change.pressed) break
                                    hitTest(docState.value, toWorld(change.position), currentZoom)?.let { erased.add(it.id) }
                                    change.consume()
                                }
                                if (erased.isNotEmpty()) {
                                    var next = docState.value
                                    for (id in erased) next = next.deleteElement(id)
                                    if (selectedId in erased) selectedId = null
                                    commit(next)
                                }
                            }

                            ExcalidrawTool.PEN -> {
                                val points = ArrayList<Offset>()
                                points.add(Offset.Zero)
                                liveStart = startWorld
                                liveCurrent = startWorld
                                livePoints = points
                                while (true) {
                                    val event = awaitPointerEvent()
                                    val change = event.changes.firstOrNull { it.id == down.id } ?: break
                                    if (!change.pressed) break
                                    val world = toWorld(change.position)
                                    val relative = world - startWorld
                                    if (points.isEmpty() || (points.last() - relative).getDistance() > 0.5f) {
                                        points.add(relative)
                                        livePoints = points.toList()
                                        liveCurrent = world
                                    }
                                    change.consume()
                                }
                                liveStart = null
                                liveCurrent = null
                                livePoints = emptyList()
                                if (points.size > 1) {
                                    val element = ExcalidrawDocument.newFreedraw(
                                        x = startWorld.x,
                                        y = startWorld.y,
                                        points = points.map { ExcalidrawPoint(it.x, it.y) },
                                        strokeColor = strokeColor,
                                        strokeWidth = strokeWidth,
                                    )
                                    commit(docState.value.addElements(listOf(element)))
                                }
                            }

                            ExcalidrawTool.RECT, ExcalidrawTool.ELLIPSE, ExcalidrawTool.DIAMOND -> {
                                activeGesture = ActiveGesture(GestureType.SHAPE, startWorld)
                                liveStart = startWorld
                                liveCurrent = startWorld
                                while (true) {
                                    val event = awaitPointerEvent()
                                    val change = event.changes.firstOrNull { it.id == down.id } ?: break
                                    if (!change.pressed) break
                                    liveCurrent = toWorld(change.position)
                                    change.consume()
                                }
                                val end = liveCurrent ?: startWorld
                                liveStart = null
                                liveCurrent = null
                                activeGesture = null
                                val x = min(startWorld.x, end.x)
                                val y = min(startWorld.y, end.y)
                                val w = abs(end.x - startWorld.x)
                                val h = abs(end.y - startWorld.y)
                                if (w > 2f || h > 2f) {
                                    val element = when (tool) {
                                        ExcalidrawTool.RECT -> ExcalidrawDocument.newRectangle(
                                            x, y, max(w, 2f), max(h, 2f), strokeColor, backgroundColor, strokeWidth,
                                        )
                                        ExcalidrawTool.ELLIPSE -> ExcalidrawDocument.newEllipse(
                                            x, y, max(w, 2f), max(h, 2f), strokeColor, backgroundColor, strokeWidth,
                                        )
                                        else -> ExcalidrawDocument.newDiamond(
                                            x, y, max(w, 2f), max(h, 2f), strokeColor, backgroundColor, strokeWidth,
                                        )
                                    }
                                    selectedId = element.id
                                    commit(docState.value.addElements(listOf(element)))
                                }
                            }

                            ExcalidrawTool.LINE, ExcalidrawTool.ARROW -> {
                                activeGesture = ActiveGesture(GestureType.LINE, startWorld)
                                liveStart = startWorld
                                liveCurrent = startWorld
                                while (true) {
                                    val event = awaitPointerEvent()
                                    val change = event.changes.firstOrNull { it.id == down.id } ?: break
                                    if (!change.pressed) break
                                    liveCurrent = toWorld(change.position)
                                    change.consume()
                                }
                                val end = liveCurrent ?: startWorld
                                liveStart = null
                                liveCurrent = null
                                activeGesture = null
                                val dx = end.x - startWorld.x
                                val dy = end.y - startWorld.y
                                if (sqrt(dx * dx + dy * dy) > 2f) {
                                    val points = listOf(ExcalidrawPoint(0f, 0f), ExcalidrawPoint(dx, dy))
                                    val element = if (tool == ExcalidrawTool.ARROW) {
                                        ExcalidrawDocument.newArrow(startWorld.x, startWorld.y, points, strokeColor, strokeWidth)
                                    } else {
                                        ExcalidrawDocument.newLine(startWorld.x, startWorld.y, points, strokeColor, strokeWidth)
                                    }
                                    selectedId = element.id
                                    commit(docState.value.addElements(listOf(element)))
                                }
                            }
                        }
                    }
                }
                .pointerInput(Unit) {
                    awaitPointerEventScope {
                        while (true) {
                            val event = awaitPointerEvent()
                            if (event.type == PointerEventType.Scroll) {
                                val change = event.changes.firstOrNull() ?: continue
                                val delta = change.scrollDelta.y
                                if (delta != 0f) {
                                    val oldZoom = zoomState.value
                                    val factor = if (delta > 0f) 0.9f else 1.1f
                                    val newZoom = (oldZoom * factor).coerceIn(0.2f, 4f)
                                    val cursorWorld = screenToWorld(
                                        change.position, density, panState.value, oldZoom,
                                    )
                                    val cursorWorldUnits = Offset(
                                        change.position.x / density,
                                        change.position.y / density,
                                    )
                                    pan = cursorWorldUnits - cursorWorld * newZoom
                                    zoom = newZoom
                                    change.consume()
                                }
                            }
                        }
                    }
                },
        ) {
            drawRect(viewBackground)
            withTransform({
                translate(pan.x * density, pan.y * density)
                scale(density * zoom, density * zoom, pivot = Offset.Zero)
            }) {
                val renderable = doc.renderableElements
                for (element in renderable) {
                    val offset = if (element.id == selectedId) dragOffset else Offset.Zero
                    drawExcalidrawElement(element, offset, textMeasurer)
                }
                drawLivePreview(
                    tool = tool,
                    start = liveStart,
                    current = liveCurrent,
                    points = livePoints,
                    strokeColor = parseHexColor(strokeColor) ?: Color.Black,
                    backgroundColor = parseHexColor(backgroundColor) ?: Color.Transparent,
                    strokeWidth = strokeWidth,
                )
                val selected = selectedId?.let { id -> renderable.firstOrNull { it.id == id } }
                if (selected != null) {
                    val offset = dragOffset
                    val bounds = elementBounds(selected).translate(offset.x, offset.y)
                    drawRect(
                        color = colors.primary,
                        topLeft = bounds.topLeft,
                        size = bounds.size,
                        style = Stroke(width = 1.5f / zoom),
                    )
                    val handle = 4f / zoom
                    for (corner in listOf(
                        bounds.topLeft,
                        bounds.topRight,
                        bounds.bottomLeft,
                        bounds.bottomRight,
                    )) {
                        drawCircle(colors.primary, radius = handle, center = corner)
                    }
                }
            }
        }

        // Dragging live points / keyboard focus handling is in pointerInput above.
        val pendingTextPosition = textDialogPosition
        if (pendingTextPosition != null) {
            ExcalidrawTextDialog(
                onDismiss = { textDialogPosition = null },
                onConfirm = { value ->
                    textDialogPosition = null
                    if (value.isNotBlank()) {
                        val element = ExcalidrawDocument.newText(
                            x = pendingTextPosition.x,
                            y = pendingTextPosition.y,
                            text = value,
                            fontSize = 20f,
                            strokeColor = strokeColor,
                        )
                        selectedId = element.id
                        commit(docState.value.addElements(listOf(element)))
                    }
                },
            )
        }

        // Toolbar
        Column(
            modifier = Modifier
                .align(Alignment.BottomCenter)
                .padding(16.dp),
            horizontalAlignment = Alignment.CenterHorizontally,
            verticalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            Surface(
                shape = MaterialTheme.shapes.large,
                color = colors.surfaceContainerHigh,
                tonalElevation = 2.dp,
                shadowElevation = 4.dp,
            ) {
                Row(
                    modifier = Modifier
                        .horizontalScroll(rememberScrollState())
                        .padding(horizontal = 8.dp, vertical = 6.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(4.dp),
                ) {
                    StrokeSwatches(strokeColor, ::applyStrokeColor)
                    Spacer(Modifier.width(6.dp))
                    BackgroundSwatches(backgroundColor, ::applyBackgroundColor)
                    Spacer(Modifier.width(6.dp))
                    for (width in listOf(1f, 2f, 4f, 8f)) {
                        ToolbarChip(
                            label = width.toInt().toString(),
                            selected = strokeWidth == width,
                            onClick = { applyStrokeWidth(width) },
                        )
                    }
                }
            }
            Surface(
                shape = MaterialTheme.shapes.large,
                color = colors.surfaceContainerHigh,
                tonalElevation = 2.dp,
                shadowElevation = 4.dp,
            ) {
                Row(
                    modifier = Modifier
                        .horizontalScroll(rememberScrollState())
                        .padding(horizontal = 8.dp, vertical = 6.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(4.dp),
                ) {
                    for (item in ExcalidrawTool.entries) {
                        ToolButton(
                            glyph = item.glyph,
                            label = item.label,
                            selected = tool == item,
                            onClick = {
                                tool = item
                                if (item != ExcalidrawTool.SELECT && item != ExcalidrawTool.ERASER) {
                                    selectedId = null
                                }
                            },
                        )
                    }
                    Spacer(Modifier.width(6.dp))
                    ToolbarTextButton("元に戻す", enabled = undoStack.isNotEmpty(), onClick = ::undo)
                    ToolbarTextButton("やり直す", enabled = redoStack.isNotEmpty(), onClick = ::redo)
                    Spacer(Modifier.width(6.dp))
                    ToolbarTextButton("−", enabled = zoom > 0.2f, onClick = { zoom = (zoom * 0.9f).coerceAtLeast(0.2f) })
                    Text(
                        "${(zoom * 100).toInt()}%",
                        style = MaterialTheme.typography.labelSmall,
                        color = colors.onSurfaceVariant,
                        modifier = Modifier
                            .clip(RoundedCornerShape(8.dp))
                            .clickable {
                                zoom = 1f
                                pan = Offset.Zero
                            }
                            .padding(horizontal = 4.dp, vertical = 6.dp),
                    )
                    ToolbarTextButton("＋", enabled = zoom < 4f, onClick = { zoom = (zoom * 1.1f).coerceAtMost(4f) })
                }
            }
        }
    }
}

@Composable
private fun ExcalidrawTextDialog(
    onDismiss: () -> Unit,
    onConfirm: (String) -> Unit,
) {
    var value by remember { mutableStateOf("") }
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text("テキストを追加") },
        text = {
            OutlinedTextField(
                value = value,
                onValueChange = { value = it },
                label = { Text("内容") },
                singleLine = false,
                modifier = Modifier.testTag("excalidraw-text-field"),
            )
        },
        confirmButton = {
            TextButton(onClick = { onConfirm(value) }) { Text("追加") }
        },
        dismissButton = {
            TextButton(onClick = onDismiss) { Text("キャンセル") }
        },
    )
}

@Composable
private fun ToolButton(
    glyph: String,
    label: String,
    selected: Boolean,
    onClick: () -> Unit,
) {
    val colors = MaterialTheme.colorScheme
    Surface(
        shape = MaterialTheme.shapes.small,
        color = if (selected) colors.primaryContainer else Color.Transparent,
        modifier = Modifier
            .clickable(onClick = onClick)
            .semantics { contentDescription = label },
    ) {
        Column(
            modifier = Modifier.padding(horizontal = 6.dp, vertical = 4.dp),
            horizontalAlignment = Alignment.CenterHorizontally,
        ) {
            Text(
                glyph,
                style = MaterialTheme.typography.titleMedium,
                color = if (selected) colors.onPrimaryContainer else colors.onSurface,
            )
            Text(
                label,
                style = MaterialTheme.typography.labelSmall.copy(fontSize = 9.sp),
                color = if (selected) colors.onPrimaryContainer else colors.onSurfaceVariant,
            )
        }
    }
}

@Composable
private fun ToolbarChip(label: String, selected: Boolean, onClick: () -> Unit) {
    val colors = MaterialTheme.colorScheme
    Surface(
        shape = RoundedCornerShape(8.dp),
        color = if (selected) colors.primaryContainer else Color.Transparent,
        modifier = Modifier
            .clip(RoundedCornerShape(8.dp))
            .clickable(onClick = onClick),
    ) {
        Text(
            label,
            style = MaterialTheme.typography.labelMedium,
            color = if (selected) colors.onPrimaryContainer else colors.onSurfaceVariant,
            modifier = Modifier.padding(horizontal = 8.dp, vertical = 6.dp),
        )
    }
}

@Composable
private fun ToolbarTextButton(label: String, enabled: Boolean, onClick: () -> Unit) {
    val colors = MaterialTheme.colorScheme
    Text(
        label,
        style = MaterialTheme.typography.labelMedium,
        color = if (enabled) colors.onSurface else colors.onSurfaceVariant.copy(alpha = 0.4f),
        modifier = Modifier
            .clip(RoundedCornerShape(8.dp))
            .clickable(enabled = enabled, onClick = onClick)
            .padding(horizontal = 8.dp, vertical = 6.dp),
    )
}

@Composable
private fun StrokeSwatches(current: String, onSelect: (String) -> Unit) {
    val colors = listOf("#1e1e1e", "#2E5BFF", "#E03131", "#2F9E44", "#F08C00", "#9C36B5")
    Row(horizontalArrangement = Arrangement.spacedBy(4.dp)) {
        for (hex in colors) {
            val color = parseHexColor(hex) ?: Color.Black
            val selected = current == hex
            Box(
                modifier = Modifier
                    .size(24.dp)
                    .clip(CircleShape)
                    .background(color)
                    .border(
                        width = if (selected) 3.dp else 1.dp,
                        color = if (selected) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.outlineVariant,
                        shape = CircleShape,
                    )
                    .clickable { onSelect(hex) },
            )
        }
    }
}

@Composable
private fun BackgroundSwatches(current: String, onSelect: (String) -> Unit) {
    val colors = listOf("transparent", "#FFF3BF", "#D0EBFF", "#FFD8A8", "#D3F9D8", "#F3D9FA")
    Row(horizontalArrangement = Arrangement.spacedBy(4.dp)) {
        for (hex in colors) {
            val color = parseHexColor(hex) ?: Color.Transparent
            val selected = current == hex
            Box(
                modifier = Modifier
                    .size(24.dp)
                    .clip(RoundedCornerShape(6.dp))
                    .background(if (hex == "transparent") MaterialTheme.colorScheme.surface else color)
                    .border(
                        width = if (selected) 3.dp else 1.dp,
                        color = if (selected) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.outlineVariant,
                        shape = RoundedCornerShape(6.dp),
                    )
                    .clickable { onSelect(hex) },
                contentAlignment = Alignment.Center,
            ) {
                if (hex == "transparent") {
                    Text("×", style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
            }
        }
    }
}

private fun screenToWorld(position: Offset, density: Float, pan: Offset, zoom: Float): Offset {
    val worldDp = Offset(position.x / density, position.y / density)
    return (worldDp - pan) / zoom
}

private fun elementBounds(element: ExcalidrawElement): Rect {
    return if (element.isLinear || element.isFreedraw) {
        val xs = element.points.map { element.x + it.x }
        val ys = element.points.map { element.y + it.y }
        val left = xs.minOrNull() ?: element.x
        val top = ys.minOrNull() ?: element.y
        val right = xs.maxOrNull() ?: (element.x + 1f)
        val bottom = ys.maxOrNull() ?: (element.y + 1f)
        Rect(left, top, max(right, left + 1f), max(bottom, top + 1f))
    } else {
        Rect(
            left = element.x,
            top = element.y,
            right = element.x + element.width.coerceAtLeast(1f),
            bottom = element.y + element.height.coerceAtLeast(1f),
        )
    }
}

private fun hitTest(doc: ExcalidrawDocument, point: Offset, zoom: Float): ExcalidrawElement? {
    val padding = 8f / zoom
    return doc.renderableElements.lastOrNull { element ->
        val b = elementBounds(element)
        val hit = Rect(
            b.left - padding,
            b.top - padding,
            b.right + padding,
            b.bottom + padding,
        )
        when (element.type) {
            "ellipse" -> {
                val cx = (b.left + b.right) / 2f
                val cy = (b.top + b.bottom) / 2f
                val rx = max(b.width / 2f + padding, 1f)
                val ry = max(b.height / 2f + padding, 1f)
                val dx = (point.x - cx) / rx
                val dy = (point.y - cy) / ry
                dx * dx + dy * dy <= 1f
            }
            "diamond" -> {
                val cx = (b.left + b.right) / 2f
                val cy = (b.top + b.bottom) / 2f
                val rx = max(b.width / 2f + padding, 1f)
                val ry = max(b.height / 2f + padding, 1f)
                abs(point.x - cx) / rx + abs(point.y - cy) / ry <= 1f
            }
            else -> hit.contains(point)
        }
    }
}

private fun Rect.translate(dx: Float, dy: Float): Rect =
    Rect(left + dx, top + dy, right + dx, bottom + dy)

private fun DrawScope.drawExcalidrawElement(
    element: ExcalidrawElement,
    offset: Offset,
    textMeasurer: androidx.compose.ui.text.TextMeasurer,
) {
    val stroke = (parseHexColor(element.strokeColor) ?: Color.Black)
        .copy(alpha = (element.opacity / 100f).coerceIn(0f, 1f) * (parseHexColor(element.strokeColor)?.alpha ?: 1f))
    val fill = parseHexColor(element.backgroundColor)
        ?.copy(alpha = (element.opacity / 100f).coerceIn(0f, 1f) * (parseHexColor(element.backgroundColor)?.alpha ?: 1f))
    val x = element.x + offset.x
    val y = element.y + offset.y
    val center = Offset(x + element.width / 2f, y + element.height / 2f)
    rotate(degrees = element.angle, pivot = center) {
        when (element.type) {
            "rectangle" -> {
                if (fill != null && element.backgroundColor != "transparent") {
                    drawRoundRect(
                        color = fill,
                        topLeft = Offset(x, y),
                        size = Size(element.width, element.height),
                        cornerRadius = CornerRadius(10f, 10f),
                    )
                }
                drawRoundRect(
                    color = stroke,
                    topLeft = Offset(x, y),
                    size = Size(element.width, element.height),
                    cornerRadius = CornerRadius(10f, 10f),
                    style = Stroke(width = element.strokeWidth, cap = StrokeCap.Round, join = StrokeJoin.Round),
                )
            }
            "ellipse" -> {
                if (fill != null && element.backgroundColor != "transparent") {
                    drawOval(color = fill, topLeft = Offset(x, y), size = Size(element.width, element.height))
                }
                drawOval(
                    color = stroke,
                    topLeft = Offset(x, y),
                    size = Size(element.width, element.height),
                    style = Stroke(width = element.strokeWidth),
                )
            }
            "diamond" -> {
                val path = Path().apply {
                    moveTo(x + element.width / 2f, y)
                    lineTo(x + element.width, y + element.height / 2f)
                    lineTo(x + element.width / 2f, y + element.height)
                    lineTo(x, y + element.height / 2f)
                    close()
                }
                if (fill != null && element.backgroundColor != "transparent") drawPath(path, fill)
                drawPath(
                    path,
                    stroke,
                    style = Stroke(width = element.strokeWidth, join = StrokeJoin.Round),
                )
            }
            "line", "arrow" -> {
                if (element.points.isNotEmpty()) {
                    val path = Path()
                    val first = element.points.first()
                    path.moveTo(x + first.x, y + first.y)
                    for (i in 1 until element.points.size) {
                        val p = element.points[i]
                        path.lineTo(x + p.x, y + p.y)
                    }
                    drawPath(
                        path,
                        stroke,
                        style = Stroke(width = element.strokeWidth, cap = StrokeCap.Round, join = StrokeJoin.Round),
                    )
                    if (element.type == "arrow" && element.points.size >= 2) {
                        val last = element.points.last()
                        val prev = element.points[element.points.size - 2]
                        val angle = atan2((last.y - prev.y).toDouble(), (last.x - prev.x).toDouble())
                        val length = max(10f, element.strokeWidth * 4f)
                        val tip = Offset(x + last.x, y + last.y)
                        for (delta in listOf(-Math.PI / 7.0, Math.PI / 7.0)) {
                            val a = angle + delta + Math.PI
                            val end = Offset(
                                tip.x + (cos(a) * length).toFloat(),
                                tip.y + (sin(a) * length).toFloat(),
                            )
                            drawLine(stroke, tip, end, strokeWidth = element.strokeWidth, cap = StrokeCap.Round)
                        }
                    }
                }
            }
            "freedraw" -> {
                if (element.points.isNotEmpty()) {
                    val path = Path()
                    val first = element.points.first()
                    path.moveTo(x + first.x, y + first.y)
                    for (i in 1 until element.points.size) {
                        val p = element.points[i]
                        path.lineTo(x + p.x, y + p.y)
                    }
                    drawPath(
                        path,
                        stroke,
                        style = Stroke(width = element.strokeWidth, cap = StrokeCap.Round, join = StrokeJoin.Round),
                    )
                }
            }
            "text" -> {
                val fontSize = (element.fontSize / (density * fontScale)).sp
                drawText(
                    textMeasurer = textMeasurer,
                    text = AnnotatedString(element.text),
                    topLeft = Offset(x, y),
                    style = TextStyle(
                        color = stroke,
                        fontSize = fontSize,
                        fontWeight = FontWeight.Normal,
                    ),
                )
            }
        }
    }
}

private fun DrawScope.drawLivePreview(
    tool: ExcalidrawTool,
    start: Offset?,
    current: Offset?,
    points: List<Offset>,
    strokeColor: Color,
    backgroundColor: Color,
    strokeWidth: Float,
) {
    val style = Stroke(width = strokeWidth, cap = StrokeCap.Round, join = StrokeJoin.Round)
    when (tool) {
        ExcalidrawTool.PEN -> {
            if (start != null && points.size > 1) {
                val path = Path()
                path.moveTo(start.x + points[0].x, start.y + points[0].y)
                for (i in 1 until points.size) {
                    path.lineTo(start.x + points[i].x, start.y + points[i].y)
                }
                drawPath(path, strokeColor, style = style)
            }
        }
        ExcalidrawTool.RECT, ExcalidrawTool.ELLIPSE, ExcalidrawTool.DIAMOND -> {
            if (start != null && current != null) {
                val x = min(start.x, current.x)
                val y = min(start.y, current.y)
                val w = abs(current.x - start.x)
                val h = abs(current.y - start.y)
                val rectStyle = Stroke(width = strokeWidth)
                when (tool) {
                    ExcalidrawTool.RECT -> {
                        if (backgroundColor != Color.Transparent) {
                            drawRoundRect(backgroundColor, Offset(x, y), Size(w, h), CornerRadius(10f, 10f))
                        }
                        drawRoundRect(strokeColor, Offset(x, y), Size(w, h), CornerRadius(10f, 10f), style = rectStyle)
                    }
                    ExcalidrawTool.ELLIPSE -> {
                        if (backgroundColor != Color.Transparent) {
                            drawOval(backgroundColor, Offset(x, y), Size(w, h))
                        }
                        drawOval(strokeColor, Offset(x, y), Size(w, h), style = rectStyle)
                    }
                    else -> {
                        val path = Path().apply {
                            moveTo(x + w / 2f, y)
                            lineTo(x + w, y + h / 2f)
                            lineTo(x + w / 2f, y + h)
                            lineTo(x, y + h / 2f)
                            close()
                        }
                        if (backgroundColor != Color.Transparent) drawPath(path, backgroundColor)
                        drawPath(path, strokeColor, style = rectStyle)
                    }
                }
            }
        }
        ExcalidrawTool.LINE, ExcalidrawTool.ARROW -> {
            if (start != null && current != null) {
                drawLine(strokeColor, start, current, strokeWidth = strokeWidth, cap = StrokeCap.Round)
                if (tool == ExcalidrawTool.ARROW) {
                    val angle = atan2((current.y - start.y).toDouble(), (current.x - start.x).toDouble())
                    val length = max(10f, strokeWidth * 4f)
                    for (delta in listOf(-Math.PI / 7.0, Math.PI / 7.0)) {
                        val a = angle + delta + Math.PI
                        drawLine(
                            strokeColor,
                            current,
                            Offset(
                                current.x + (cos(a) * length).toFloat(),
                                current.y + (sin(a) * length).toFloat(),
                            ),
                            strokeWidth = strokeWidth,
                            cap = StrokeCap.Round,
                        )
                    }
                }
            }
        }
        else -> Unit
    }
}

private fun parseHexColor(hex: String?): Color? {
    if (hex == null) return null
    val trimmed = hex.trim()
    if (!trimmed.startsWith("#")) {
        return when (trimmed.lowercase()) {
            "transparent", "none", "" -> null
            "black" -> Color.Black
            "white" -> Color.White
            "red" -> Color.Red
            "blue" -> Color.Blue
            "green" -> Color.Green
            else -> null
        }
    }
    val raw = trimmed.removePrefix("#")
    return when (raw.length) {
        3 -> {
            val r = raw[0].digitToIntOrNull(16) ?: return null
            val g = raw[1].digitToIntOrNull(16) ?: return null
            val b = raw[2].digitToIntOrNull(16) ?: return null
            Color((255 shl 24) or (r * 17 shl 16) or (g * 17 shl 8) or (b * 17),)
        }
        6 -> {
            val rgb = raw.toLongOrNull(16) ?: return null
            val r = ((rgb shr 16) and 0xFF).toInt()
            val g = ((rgb shr 8) and 0xFF).toInt()
            val b = (rgb and 0xFF).toInt()
            Color((255 shl 24) or (r shl 16) or (g shl 8) or b)
        }
        8 -> {
            val rgba = raw.toLongOrNull(16) ?: return null
            val r = ((rgba shr 24) and 0xFF).toInt()
            val g = ((rgba shr 16) and 0xFF).toInt()
            val b = ((rgba shr 8) and 0xFF).toInt()
            val a = (rgba and 0xFF).toInt()
            Color((a shl 24) or (r shl 16) or (g shl 8) or b)
        }
        else -> null
    }
}
