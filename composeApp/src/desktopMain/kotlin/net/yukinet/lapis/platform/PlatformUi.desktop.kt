package net.yukinet.lapis.platform

import androidx.compose.foundation.draganddrop.dragAndDropTarget
import androidx.compose.material3.ColorScheme
import androidx.compose.ui.ExperimentalComposeUiApi
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.ui.Modifier
import androidx.compose.ui.draganddrop.DragAndDropEvent
import androidx.compose.ui.draganddrop.DragAndDropTarget
import androidx.compose.ui.draganddrop.DragData
import androidx.compose.ui.draganddrop.dragData
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.toComposeImageBitmap
import java.awt.Desktop
import java.awt.Toolkit
import java.awt.datatransfer.DataFlavor
import java.awt.image.BufferedImage
import java.io.ByteArrayOutputStream
import java.io.File
import java.net.URI
import javax.imageio.ImageIO
import javax.swing.JFileChooser
import javax.swing.filechooser.FileNameExtensionFilter

@Composable
actual fun rememberFolderPickerLauncher(onPicked: (String?) -> Unit): FolderPickerLauncher {
    return remember(onPicked) {
        FolderPickerLauncher {
            val chooser = JFileChooser().apply {
                fileSelectionMode = JFileChooser.DIRECTORIES_ONLY
                dialogTitle = "ローカル Vault フォルダを選択"
            }
            val result = runCatching { chooser.showOpenDialog(null) }.getOrNull()
            if (result == JFileChooser.APPROVE_OPTION) {
                onPicked(chooser.selectedFile?.absolutePath)
            } else {
                onPicked(null)
            }
        }
    }
}

@Composable
actual fun rememberFilePickerLauncher(onPicked: (PickedFile?) -> Unit): FilePickerLauncher {
    return remember(onPicked) {
        FilePickerLauncher {
            val chooser = JFileChooser().apply {
                dialogTitle = "画像・添付ファイルを選択"
                fileSelectionMode = JFileChooser.FILES_ONLY
                fileFilter = FileNameExtensionFilter(
                    "画像・PDF",
                    "png", "jpg", "jpeg", "webp", "gif", "svg", "pdf",
                )
            }
            val result = runCatching { chooser.showOpenDialog(null) }.getOrNull()
            val file: File? = if (result == JFileChooser.APPROVE_OPTION) chooser.selectedFile else null
            if (file == null) {
                onPicked(null)
            } else {
                val bytes = runCatching { file.readBytes() }.getOrNull()
                onPicked(bytes?.let { PickedFile(file.name, it) })
            }
        }
    }
}

@Composable
actual fun rememberClipboardImageReader(): () -> PickedFile? {
    return remember {
        {
            runCatching {
                val clipboard = Toolkit.getDefaultToolkit().systemClipboard
                if (!clipboard.isDataFlavorAvailable(DataFlavor.imageFlavor)) return@runCatching null
                val image = clipboard.getData(DataFlavor.imageFlavor) as? java.awt.Image ?: return@runCatching null
                val buffered = if (image is BufferedImage) {
                    image
                } else {
                    val width = image.getWidth(null).coerceAtLeast(1)
                    val height = image.getHeight(null).coerceAtLeast(1)
                    BufferedImage(width, height, BufferedImage.TYPE_INT_ARGB).also { target ->
                        val g = target.createGraphics()
                        g.drawImage(image, 0, 0, null)
                        g.dispose()
                    }
                }
                val out = ByteArrayOutputStream()
                ImageIO.write(buffered, "png", out)
                PickedFile("paste-${System.currentTimeMillis()}.png", out.toByteArray())
            }.getOrNull()
        }
    }
}

actual fun loadImageBitmap(bytes: ByteArray): ImageBitmap? =
    runCatching { org.jetbrains.skia.Image.makeFromEncoded(bytes).toComposeImageBitmap() }.getOrNull()

actual fun openExternalUrl(url: String) {
    runCatching {
        if (Desktop.isDesktopSupported()) {
            Desktop.getDesktop().browse(URI(url))
        }
    }
}

@Composable
actual fun platformColorScheme(darkTheme: Boolean, seed: Color): ColorScheme? = null

@OptIn(ExperimentalComposeUiApi::class)
@Composable
actual fun Modifier.platformFileDropTarget(onFiles: (List<PickedFile>) -> Unit): Modifier {
    val currentHandler = rememberUpdatedState(onFiles)
    val target = remember {
        object : DragAndDropTarget {
            override fun onDrop(event: DragAndDropEvent): Boolean {
                val data = event.dragData()
                if (data is DragData.FilesList) {
                    val picked = data.readFiles().mapNotNull { rawPath ->
                        runCatching {
                            val file = File(rawPath)
                            if (!file.isFile) return@runCatching null
                            PickedFile(file.name, file.readBytes())
                        }.getOrNull()
                    }
                    if (picked.isNotEmpty()) {
                        currentHandler.value(picked)
                        return true
                    }
                }
                return false
            }
        }
    }
    return dragAndDropTarget(
        shouldStartDragAndDrop = { event -> event.dragData() is DragData.FilesList },
        target = target,
    )
}
