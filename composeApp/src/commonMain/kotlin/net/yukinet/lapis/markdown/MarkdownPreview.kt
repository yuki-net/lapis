package net.yukinet.lapis.markdown

import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.ClickableText
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import net.yukinet.lapis.markdown.MarkdownBlock.CodeBlock
import net.yukinet.lapis.markdown.MarkdownBlock.Heading
import net.yukinet.lapis.markdown.MarkdownBlock.HorizontalRule
import net.yukinet.lapis.markdown.MarkdownBlock.ImageBlock
import net.yukinet.lapis.markdown.MarkdownBlock.ListBlock
import net.yukinet.lapis.markdown.MarkdownBlock.Paragraph
import net.yukinet.lapis.markdown.MarkdownBlock.Quote
import net.yukinet.lapis.markdown.MarkdownBlock.Table
import net.yukinet.lapis.markdown.InlineSpan
import net.yukinet.lapis.markdown.MarkdownParser
import net.yukinet.lapis.platform.loadImageBitmap
import net.yukinet.lapis.shared.markdown.MarkdownFrontMatter
import net.yukinet.lapis.shared.markdown.MarkdownLinks
import net.yukinet.lapis.shared.model.NodeType
import net.yukinet.lapis.shared.model.VaultNode
import net.yukinet.lapis.shared.model.fileNameOf

@Composable
fun MarkdownPreview(
    markdown: String,
    currentNotePath: String,
    nodes: List<VaultNode>,
    onLinkClick: (target: String) -> Unit,
    onResolveAsset: suspend (nodeId: String) -> ByteArray?,
    modifier: Modifier = Modifier,
    scrollState: androidx.compose.foundation.ScrollState = rememberScrollState(),
) {
    val frontMatter = remember(markdown) { MarkdownFrontMatter.parse(markdown) }
    val blocks = remember(frontMatter.body) { MarkdownParser.parseBlocks(frontMatter.body) }
    val knownPaths = remember(nodes) { nodes.map { it.path }.toSet() }
    val nodeTypes = remember(nodes) { nodes.associate { it.path to it.type } }
    val colors = MaterialTheme.colorScheme
    val inlineImageRenderer: @Composable (String, String) -> Unit = { alt, target ->
        val resolved = remember(target, currentNotePath, knownPaths) {
            MarkdownLinks.resolveTarget(target, currentNotePath, knownPaths)
        }
        ImageBlockView(
            alt = alt,
            target = target,
            resolvedPath = resolved,
            resolvedIsAsset = resolved?.let { nodeTypes[it] } != NodeType.MD,
            onLinkClick = onLinkClick,
            onResolveAsset = onResolveAsset,
        )
    }

    Column(
        modifier = modifier
            .verticalScroll(scrollState)
            .padding(horizontal = 24.dp, vertical = 20.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        if (frontMatter.present) {
            Surface(
                shape = MaterialTheme.shapes.medium,
                color = colors.surfaceContainerLow,
                tonalElevation = 0.dp,
            ) {
                Column(
                    modifier = Modifier.padding(horizontal = 16.dp, vertical = 12.dp),
                    verticalArrangement = Arrangement.spacedBy(6.dp),
                ) {
                    val title = frontMatter.title
                    if (!title.isNullOrBlank()) {
                        Text(title, style = MaterialTheme.typography.titleMedium, color = colors.onSurface)
                    }
                    if (frontMatter.tags.isNotEmpty()) {
                        Text(
                            frontMatter.tags.joinToString("  ") { "#$it" },
                            style = MaterialTheme.typography.labelMedium,
                            color = colors.primary,
                        )
                    }
                    Text(
                        "YAML フロントマター保持",
                        style = MaterialTheme.typography.labelSmall,
                        color = colors.onSurfaceVariant,
                    )
                }
            }
        }
        for (block in blocks) {
            when (block) {
                is Heading -> HeadingBlock(block)
                is Paragraph -> InlineText(
                    block.text,
                    onLinkClick = onLinkClick,
                    style = MaterialTheme.typography.bodyMedium,
                    onRenderImage = inlineImageRenderer,
                )
                is CodeBlock -> CodeBlockView(block)
                is Quote -> QuoteBlock(block, onLinkClick, inlineImageRenderer)
                is ListBlock -> ListBlockView(block, onLinkClick, inlineImageRenderer)
                is Table -> TableBlock(block, onLinkClick, inlineImageRenderer)
                is HorizontalRule -> HorizontalDivider(color = colors.outlineVariant)
                is ImageBlock -> {
                    val resolved = remember(block.target, currentNotePath, knownPaths) {
                        MarkdownLinks.resolveTarget(block.target, currentNotePath, knownPaths)
                    }
                    ImageBlockView(
                        alt = block.alt,
                        target = block.target,
                        resolvedPath = resolved,
                        resolvedIsAsset = resolved?.let { nodeTypes[it] } != NodeType.MD,
                        onLinkClick = onLinkClick,
                        onResolveAsset = onResolveAsset,
                    )
                }
            }
        }
    }
}

@Composable
private fun HeadingBlock(block: Heading) {
    val style = when (block.level) {
        1 -> MaterialTheme.typography.headlineMedium.copy(fontSize = 26.sp, lineHeight = 34.sp)
        2 -> MaterialTheme.typography.headlineSmall.copy(fontSize = 22.sp, lineHeight = 30.sp)
        3 -> MaterialTheme.typography.titleMedium.copy(fontSize = 18.sp, lineHeight = 26.sp)
        else -> MaterialTheme.typography.bodyLarge.copy(fontWeight = FontWeight.SemiBold)
    }
    InlineText(block.text, style = style, onLinkClick = {})
}

@Composable
private fun CodeBlockView(block: CodeBlock) {
    Surface(
        shape = MaterialTheme.shapes.small,
        color = MaterialTheme.colorScheme.surfaceContainerHigh,
        modifier = Modifier.fillMaxWidth(),
    ) {
        Column(modifier = Modifier.padding(14.dp)) {
            if (block.language.isNotBlank()) {
                Text(
                    block.language,
                    style = MaterialTheme.typography.labelSmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    modifier = Modifier.padding(bottom = 6.dp),
                )
            }
            Text(
                text = block.code,
                style = MaterialTheme.typography.bodyMedium.copy(
                    fontFamily = FontFamily.Monospace,
                    fontSize = 14.sp,
                    lineHeight = 21.sp,
                ),
                color = MaterialTheme.colorScheme.onSurface,
                modifier = Modifier.horizontalScroll(rememberScrollState()),
            )
        }
    }
}

@Composable
private fun QuoteBlock(
    block: Quote,
    onLinkClick: (String) -> Unit,
    onRenderImage: (@Composable (String, String) -> Unit)? = null,
) {
    Row(modifier = Modifier.fillMaxWidth()) {
        Box(
            modifier = Modifier
                .width(4.dp)
                .heightIn(min = 24.dp)
                .background(MaterialTheme.colorScheme.primary, RoundedCornerShape(2.dp)),
        )
        Spacer(Modifier.width(12.dp))
        InlineText(
            block.text,
            onLinkClick = onLinkClick,
            style = MaterialTheme.typography.bodyMedium,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            modifier = Modifier.weight(1f),
            onRenderImage = onRenderImage,
        )
    }
}

@Composable
private fun ListBlockView(
    block: ListBlock,
    onLinkClick: (String) -> Unit,
    onRenderImage: (@Composable (String, String) -> Unit)? = null,
) {
    Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
        for (item in block.items) {
            Row(modifier = Modifier.padding(start = (item.indent * 4).dp)) {
                Text(
                    text = if (item.ordered) "${item.number}." else "•",
                    style = MaterialTheme.typography.bodyMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    modifier = Modifier.widthIn(min = 22.dp),
                )
                InlineText(
                    item.text,
                    onLinkClick = onLinkClick,
                    style = MaterialTheme.typography.bodyMedium,
                    modifier = Modifier.weight(1f),
                    onRenderImage = onRenderImage,
                )
            }
        }
    }
}

@Composable
private fun TableBlock(
    block: Table,
    onLinkClick: (String) -> Unit,
    onRenderImage: (@Composable (String, String) -> Unit)? = null,
) {
    val colors = MaterialTheme.colorScheme
    Surface(
        shape = MaterialTheme.shapes.small,
        color = colors.surfaceContainerLow,
        modifier = Modifier.fillMaxWidth(),
    ) {
        Column(modifier = Modifier.horizontalScroll(rememberScrollState())) {
            Row(modifier = Modifier.background(colors.surfaceContainerHigh)) {
                for (cell in block.header) {
                    InlineText(
                        cell,
                        onLinkClick = onLinkClick,
                        style = MaterialTheme.typography.labelLarge,
                        modifier = Modifier
                            .widthIn(min = 120.dp)
                            .padding(horizontal = 12.dp, vertical = 8.dp),
                        onRenderImage = onRenderImage,
                    )
                }
            }
            for (row in block.rows) {
                HorizontalDivider(color = colors.outlineVariant)
                Row {
                    for (cell in row) {
                        InlineText(
                            cell.ifBlank { " " },
                            onLinkClick = onLinkClick,
                            style = MaterialTheme.typography.bodySmall,
                            modifier = Modifier
                                .widthIn(min = 120.dp)
                                .padding(horizontal = 12.dp, vertical = 8.dp),
                            onRenderImage = onRenderImage,
                        )
                    }
                }
            }
        }
    }
}

@Composable
private fun ImageBlockView(
    alt: String,
    target: String,
    resolvedPath: String?,
    resolvedIsAsset: Boolean,
    onLinkClick: (String) -> Unit,
    onResolveAsset: suspend (nodeId: String) -> ByteArray?,
) {
    val colors = MaterialTheme.colorScheme
    if (resolvedPath == null) {
        Surface(
            shape = MaterialTheme.shapes.small,
            color = colors.errorContainer,
            modifier = Modifier.fillMaxWidth(),
        ) {
            Text(
                "画像が見つかりません: $target",
                style = MaterialTheme.typography.bodySmall,
                color = colors.onErrorContainer,
                modifier = Modifier.padding(12.dp),
            )
        }
        return
    }
    val bytes by produceState<ByteArray?>(initialValue = null, resolvedPath) {
        value = onResolveAsset(resolvedPath)
    }
    val bitmap: ImageBitmap? = remember(bytes) { bytes?.let { loadImageBitmap(it) } }
    if (resolvedIsAsset && bitmap != null) {
        Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
            Image(
                bitmap = bitmap,
                contentDescription = alt,
                contentScale = ContentScale.Fit,
                modifier = Modifier
                    .widthIn(max = 640.dp)
                    .heightIn(max = 460.dp)
                    .clip(MaterialTheme.shapes.medium)
                    .clickable { onLinkClick(target) },
            )
            if (alt.isNotBlank()) {
                Text(
                    alt,
                    style = MaterialTheme.typography.labelSmall,
                    color = colors.onSurfaceVariant,
                )
            }
        }
    } else {
        Surface(
            shape = MaterialTheme.shapes.small,
            color = colors.surfaceContainerLow,
            modifier = Modifier
                .fillMaxWidth()
                .clickable { onLinkClick(target) },
        ) {
            Row(
                modifier = Modifier.padding(14.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                Text(
                    if (bitmap == null && resolvedIsAsset) "…" else "▣",
                    style = MaterialTheme.typography.titleMedium,
                    color = colors.primary,
                )
                Column {
                    Text(
                        alt.ifBlank { fileNameOf(resolvedPath) },
                        style = MaterialTheme.typography.bodyMedium,
                        color = colors.onSurface,
                    )
                    Text(
                        resolvedPath,
                        style = MaterialTheme.typography.labelSmall,
                        color = colors.onSurfaceVariant,
                    )
                }
            }
        }
    }
}

@Composable
private fun InlineText(
    text: String,
    onLinkClick: (String) -> Unit,
    style: TextStyle,
    modifier: Modifier = Modifier,
    color: Color = MaterialTheme.colorScheme.onSurface,
    onRenderImage: (@Composable (String, String) -> Unit)? = null,
) {
    val spans = remember(text) { MarkdownParser.parseInline(text) }
    val colors = MaterialTheme.colorScheme
    val imageSpans = remember(spans) { spans.filter { it.isImage && !it.linkTarget.isNullOrBlank() } }
    val annotated = buildAnnotatedString {
        for (span in spans) {
            val start = length
            append(span.text)
            val end = length
            if (span.code) {
                addStyle(
                    SpanStyle(
                        fontFamily = FontFamily.Monospace,
                        fontSize = 14.sp,
                        background = colors.surfaceContainerHigh,
                    ),
                    start,
                    end,
                )
            }
            if (span.bold) addStyle(SpanStyle(fontWeight = FontWeight.Bold), start, end)
            if (span.italic) addStyle(SpanStyle(fontStyle = FontStyle.Italic), start, end)
            if (span.strike) addStyle(SpanStyle(textDecoration = TextDecoration.LineThrough), start, end)
            if (span.linkTarget != null) {
                addStyle(
                    SpanStyle(
                        color = colors.primary,
                        textDecoration = TextDecoration.Underline,
                    ),
                    start,
                    end,
                )
                addStringAnnotation(tag = "link", annotation = span.linkTarget, start = start, end = end)
            }
        }
    }
    @Suppress("DEPRECATION")
    val textComposable: @Composable () -> Unit = {
        ClickableText(
            text = annotated,
            style = style.copy(color = color),
            modifier = modifier,
            onClick = { offset ->
                val link = annotated.getStringAnnotations("link", offset, offset).firstOrNull()?.item
                if (link != null) {
                    if (MarkdownLinks.isExternal(link)) {
                        net.yukinet.lapis.platform.openExternalUrl(link)
                    } else {
                        onLinkClick(link)
                    }
                }
            },
        )
    }
    if (imageSpans.isEmpty() || onRenderImage == null) {
        textComposable()
    } else {
        Column(
            modifier = modifier,
            verticalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            ClickableText(
                text = annotated,
                style = style.copy(color = color),
                onClick = { offset ->
                    val link = annotated.getStringAnnotations("link", offset, offset).firstOrNull()?.item
                    if (link != null) {
                        if (MarkdownLinks.isExternal(link)) {
                            net.yukinet.lapis.platform.openExternalUrl(link)
                        } else {
                            onLinkClick(link)
                        }
                    }
                },
            )
            for (span in imageSpans) {
                onRenderImage(span.text, span.linkTarget.orEmpty())
            }
        }
    }
}
