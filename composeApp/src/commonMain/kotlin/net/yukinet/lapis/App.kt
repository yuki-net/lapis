package net.yukinet.lapis

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import net.yukinet.lapis.shared.app.LapisAppController
import net.yukinet.lapis.ui.LapisTheme
import net.yukinet.lapis.ui.SettingsScreen
import net.yukinet.lapis.ui.VaultSelectorScreen
import net.yukinet.lapis.ui.WorkspaceScreen

@Composable
fun App(controller: LapisAppController = remember { LapisAppController() }) {
    DisposableEffect(controller) {
        onDispose { controller.close() }
    }
    val state by controller.state.collectAsState()
    var showSettings by remember { mutableStateOf(false) }

    LapisTheme(state.settings.themeMode) {
        Surface(
            modifier = Modifier.fillMaxSize(),
            color = MaterialTheme.colorScheme.background,
        ) {
            Box(modifier = Modifier.fillMaxSize()) {
                when {
                    showSettings -> SettingsScreen(
                        state = state,
                        controller = controller,
                        onBack = { showSettings = false },
                    )
                    state.activeVault == null -> VaultSelectorScreen(
                        state = state,
                        controller = controller,
                        onOpenSettings = { showSettings = true },
                    )
                    else -> WorkspaceScreen(
                        state = state,
                        controller = controller,
                        onOpenSettings = { showSettings = true },
                    )
                }
                val error = state.error
                if (error != null) {
                    Surface(
                        modifier = Modifier
                            .align(Alignment.BottomCenter)
                            .padding(16.dp)
                            .fillMaxWidth(),
                        color = MaterialTheme.colorScheme.errorContainer,
                        shape = MaterialTheme.shapes.medium,
                        tonalElevation = 4.dp,
                    ) {
                        Row(
                            modifier = Modifier.padding(horizontal = 16.dp, vertical = 8.dp),
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            Text(
                                error,
                                style = MaterialTheme.typography.bodySmall,
                                color = MaterialTheme.colorScheme.onErrorContainer,
                                modifier = Modifier.weight(1f),
                            )
                            Spacer(Modifier.width(8.dp))
                            TextButton(onClick = { controller.clearError() }) {
                                Text("閉じる", color = MaterialTheme.colorScheme.onErrorContainer)
                            }
                        }
                    }
                }
            }
        }
    }
}
