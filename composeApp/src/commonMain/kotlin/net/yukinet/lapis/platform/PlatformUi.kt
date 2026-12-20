package net.yukinet.lapis.platform

import androidx.compose.material3.ColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap

data class PickedFile(val name: String, val bytes: ByteArray)

class FolderPickerLauncher(private val launchAction: () -> Unit) {
    fun launch() = launchAction()
}

class FilePickerLauncher(private val launchAction: () -> Unit) {
    fun launch() = launchAction()
}

@Composable
expect fun rememberFolderPickerLauncher(onPicked: (String?) -> Unit): FolderPickerLauncher

@Composable
expect fun rememberFilePickerLauncher(onPicked: (PickedFile?) -> Unit): FilePickerLauncher

@Composable
expect fun rememberClipboardImageReader(): () -> PickedFile?

expect fun loadImageBitmap(bytes: ByteArray): ImageBitmap?

expect fun openExternalUrl(url: String)

@Composable
expect fun platformColorScheme(darkTheme: Boolean, seed: Color): ColorScheme?

@Composable
expect fun Modifier.platformFileDropTarget(onFiles: (List<PickedFile>) -> Unit): Modifier
