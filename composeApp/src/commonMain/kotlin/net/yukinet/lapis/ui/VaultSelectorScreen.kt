package net.yukinet.lapis.ui

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import net.yukinet.lapis.platform.rememberFolderPickerLauncher
import net.yukinet.lapis.shared.app.LapisAppController
import net.yukinet.lapis.shared.app.LapisUiState
import net.yukinet.lapis.shared.model.VaultKind

@Composable
fun VaultSelectorScreen(
    state: LapisUiState,
    controller: LapisAppController,
    onOpenSettings: () -> Unit,
) {
    val folderPicker = rememberFolderPickerLauncher { path ->
        if (!path.isNullOrBlank()) {
            controller.registerLocalVault(path)
        }
    }
    var removeCandidate by remember { mutableStateOf<String?>(null) }
    var showServerDialog by remember { mutableStateOf(false) }
    var serverUrl by remember { mutableStateOf("") }
    var serverName by remember { mutableStateOf("") }
    val sortedVaults = remember(state.settings.vaults) {
        state.settings.vaults.sortedByDescending { it.lastUsedAt }
    }

    Box(modifier = Modifier.fillMaxSize()) {
        Column(
            modifier = Modifier
                .fillMaxSize()
                .verticalScroll(rememberScrollState())
                .padding(horizontal = 24.dp, vertical = 20.dp),
            horizontalAlignment = Alignment.CenterHorizontally,
        ) {
            Row(
                modifier = Modifier
                    .widthIn(max = 820.dp)
                    .fillMaxWidth(),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Column(modifier = Modifier.weight(1f)) {
                    Text(
                        "Lapis",
                        style = MaterialTheme.typography.headlineLarge,
                        color = MaterialTheme.colorScheme.primary,
                    )
                    Text(
                        "ローカル Vault を開いて、Markdown と Excalidraw を編集",
                        style = MaterialTheme.typography.bodyMedium,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
                TextButton(onClick = onOpenSettings) { Text("設定") }
            }
            Spacer(Modifier.height(20.dp))
            Surface(
                modifier = Modifier
                    .widthIn(max = 820.dp)
                    .fillMaxWidth(),
                shape = MaterialTheme.shapes.extraLarge,
                color = MaterialTheme.colorScheme.surfaceContainerLow,
            ) {
                Column(
                    modifier = Modifier.padding(20.dp),
                    verticalArrangement = Arrangement.spacedBy(14.dp),
                ) {
                    Text(
                        "Vault を選択",
                        style = MaterialTheme.typography.titleLarge,
                        color = MaterialTheme.colorScheme.onSurface,
                    )
                    if (state.loading) {
                        Row(
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(12.dp),
                        ) {
                            CircularProgressIndicator(modifier = Modifier.width(22.dp).height(22.dp), strokeWidth = 2.dp)
                            Text("Vault を読み込んでいます…", style = MaterialTheme.typography.bodyMedium)
                        }
                    }
                    if (sortedVaults.isEmpty()) {
                        Surface(
                            shape = MaterialTheme.shapes.large,
                            color = MaterialTheme.colorScheme.surfaceContainer,
                            modifier = Modifier.fillMaxWidth(),
                        ) {
                            Column(
                                modifier = Modifier.padding(20.dp),
                                verticalArrangement = Arrangement.spacedBy(6.dp),
                            ) {
                                Text(
                                    "登録済みの Vault はまだありません",
                                    style = MaterialTheme.typography.titleMedium,
                                )
                                Text(
                                    "ローカルフォルダを Vault として登録すると、サーバーなしで .md・画像・.excalidraw をそのまま編集できます。",
                                    style = MaterialTheme.typography.bodySmall,
                                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                                )
                            }
                        }
                    } else {
                        Column(
                            verticalArrangement = Arrangement.spacedBy(10.dp),
                            modifier = Modifier.fillMaxWidth(),
                        ) {
                            for (vault in sortedVaults) {
                                Surface(
                                    shape = MaterialTheme.shapes.large,
                                    color = MaterialTheme.colorScheme.surfaceContainerLowest,
                                    tonalElevation = 1.dp,
                                    modifier = Modifier
                                        .fillMaxWidth()
                                        .clickable { controller.selectVault(vault.id) },
                                ) {
                                    Row(
                                        modifier = Modifier.padding(horizontal = 16.dp, vertical = 14.dp),
                                        verticalAlignment = Alignment.CenterVertically,
                                        horizontalArrangement = Arrangement.spacedBy(12.dp),
                                    ) {
                                        Box(
                                            modifier = Modifier
                                                .width(42.dp)
                                                .height(42.dp),
                                            contentAlignment = Alignment.Center,
                                        ) {
                                            Surface(
                                                shape = RoundedCornerShape(12.dp),
                                                color = MaterialTheme.colorScheme.primaryContainer,
                                            ) {
                                                Text(
                                                    "▤",
                                                    style = MaterialTheme.typography.titleMedium,
                                                    color = MaterialTheme.colorScheme.onPrimaryContainer,
                                                    modifier = Modifier.padding(8.dp),
                                                )
                                            }
                                        }
                                        Column(modifier = Modifier.weight(1f)) {
                                            Row(
                                                verticalAlignment = Alignment.CenterVertically,
                                                horizontalArrangement = Arrangement.spacedBy(8.dp),
                                            ) {
                                                Text(
                                                    vault.name,
                                                    style = MaterialTheme.typography.titleMedium,
                                                    fontWeight = FontWeight.SemiBold,
                                                )
                                                Surface(
                                                    shape = RoundedCornerShape(999.dp),
                                                    color = MaterialTheme.colorScheme.primaryContainer,
                                                ) {
                                                    Text(
                                                        if (vault.kind == VaultKind.LOCAL) "Local" else "Remote",
                                                        style = MaterialTheme.typography.labelSmall,
                                                        color = MaterialTheme.colorScheme.onPrimaryContainer,
                                                        modifier = Modifier.padding(horizontal = 8.dp, vertical = 2.dp),
                                                    )
                                                }
                                            }
                                            Text(
                                                vault.location,
                                                style = MaterialTheme.typography.bodySmall,
                                                color = MaterialTheme.colorScheme.onSurfaceVariant,
                                            )
                                        }
                                        TextButton(onClick = {
                                            removeCandidate = vault.id
                                        }) { Text("履歴から解除") }
                                    }
                                }
                            }
                        }
                    }
                    Column(
                        verticalArrangement = Arrangement.spacedBy(8.dp),
                    ) {
                        Button(
                            onClick = { folderPicker.launch() },
                            shape = MaterialTheme.shapes.large,
                        ) {
                            Text("＋ ローカルフォルダを開く")
                        }
                        OutlinedButton(
                            onClick = { showServerDialog = true },
                            shape = MaterialTheme.shapes.large,
                        ) {
                            Text("＋ サーバーに接続する")
                        }
                    }
                    Text(
                        "履歴は上限なしで最終利用順に保持されます。削除したファイルは Vault 内の .lapis/trash/ に退避されます。",
                        style = MaterialTheme.typography.labelSmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
            }
        }
    }

    val candidate = removeCandidate
    if (candidate != null) {
        val vault = sortedVaults.firstOrNull { it.id == candidate }
        androidx.compose.material3.AlertDialog(
            onDismissRequest = { removeCandidate = null },
            title = { Text("履歴から解除") },
            text = {
                Text("「${vault?.name ?: candidate}」を Vault 履歴から解除します。Vault フォルダ内のファイルは削除されません。")
            },
            confirmButton = {
                TextButton(onClick = {
                    controller.removeVaultFromHistory(candidate)
                    removeCandidate = null
                }) { Text("解除") }
            },
            dismissButton = {
                TextButton(onClick = { removeCandidate = null }) { Text("キャンセル") }
            },
        )
    }

    if (showServerDialog) {
        androidx.compose.material3.AlertDialog(
            onDismissRequest = { showServerDialog = false },
            title = { Text("サーバーに接続") },
            text = {
                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    androidx.compose.material3.OutlinedTextField(
                        value = serverUrl,
                        onValueChange = { serverUrl = it },
                        label = { Text("サーバーURL") },
                        placeholder = { Text("http://localhost:8080") },
                        singleLine = true,
                    )
                    androidx.compose.material3.OutlinedTextField(
                        value = serverName,
                        onValueChange = { serverName = it },
                        label = { Text("表示名（任意）") },
                        singleLine = true,
                    )
                }
            },
            confirmButton = {
                TextButton(
                    onClick = {
                        controller.registerRemoteVault(serverUrl, serverName)
                        showServerDialog = false
                        serverUrl = ""
                        serverName = ""
                    },
                    enabled = serverUrl.isNotBlank(),
                ) { Text("接続") }
            },
            dismissButton = {
                TextButton(onClick = { showServerDialog = false }) { Text("キャンセル") }
            },
        )
    }
}
