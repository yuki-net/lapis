package net.yukinet.lapis

import androidx.compose.ui.unit.DpSize
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Window
import androidx.compose.ui.window.application
import androidx.compose.ui.window.rememberWindowState
import java.awt.GraphicsEnvironment

private fun defaultWindowSize(): DpSize {
    val config = GraphicsEnvironment.getLocalGraphicsEnvironment()
        .defaultScreenDevice
        .defaultConfiguration
    // AWT screen bounds are already in the Java2D user coordinate space (dp-equivalent).
    val logicalWidth = config.bounds.width.coerceAtLeast(480)
    val logicalHeight = config.bounds.height.coerceAtLeast(360)
    val width = minOf(1280, maxOf(480, logicalWidth - 40))
    val height = minOf(840, maxOf(360, logicalHeight - 60))
    return DpSize(width.dp, height.dp)
}

fun main() = application {
    Window(
        onCloseRequest = ::exitApplication,
        title = "Lapis",
        state = rememberWindowState(size = defaultWindowSize()),
    ) {
        App()
    }
}
