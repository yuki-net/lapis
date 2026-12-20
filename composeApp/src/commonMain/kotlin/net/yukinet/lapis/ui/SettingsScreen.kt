package net.yukinet.lapis.ui

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.MaterialTheme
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
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.unit.dp
import net.yukinet.lapis.shared.app.LapisAppController
import net.yukinet.lapis.shared.app.LapisUiState
import net.yukinet.lapis.shared.model.LinkFormat
import net.yukinet.lapis.shared.model.ThemeMode

@Composable
fun SettingsScreen(
    state: LapisUiState,
    controller: LapisAppController,
    onBack: () -> Unit,
) {
    var removeCandidate by remember { mutableStateOf<String?>(null) }
    Column(modifier = Modifier.fillMaxSize()) {
        Surface(color = MaterialTheme.colorScheme.surfaceContainerLow) {
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .padding(horizontal = 12.dp, vertical = 8.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                TextButton(onClick = onBack) { Text("← 戻る") }
                Text(
                    "設定",
                    style = MaterialTheme.typography.titleLarge,
                    modifier = Modifier.padding(start = 8.dp),
                )
            }
        }
        Column(
            modifier = Modifier
                .weight(1f)
                .fillMaxWidth()
                .verticalScroll(rememberScrollState())
                .padding(24.dp),
            horizontalAlignment = Alignment.CenterHorizontally,
        ) {
            Column(
                modifier = Modifier
                    .widthIn(max = 760.dp)
                    .fillMaxWidth(),
                verticalArrangement = Arrangement.spacedBy(18.dp),
            ) {
                SettingsSection("テーマ") {
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        ChoiceChip("OS に追従", state.settings.themeMode == ThemeMode.SYSTEM) {
                            controller.setThemeMode(ThemeMode.SYSTEM)
                        }
                        ChoiceChip("ライト", state.settings.themeMode == ThemeMode.LIGHT) {
                            controller.setThemeMode(ThemeMode.LIGHT)
                        }
                        ChoiceChip("ダーク", state.settings.themeMode == ThemeMode.DARK) {
                            controller.setThemeMode(ThemeMode.DARK)
                        }
                    }
                    Text(
                        "シードカラー #2E5BFF。Android 12 以降は Dynamic Color を優先します。",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
                SettingsSection("リンク記法") {
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        ChoiceChip(
                            "標準相対パス",
                            state.settings.linkFormat == LinkFormat.MARKDOWN_RELATIVE,
                        ) { controller.setLinkFormat(LinkFormat.MARKDOWN_RELATIVE) }
                        ChoiceChip(
                            "ウィキリンク [[...]]",
                            state.settings.linkFormat == LinkFormat.WIKILINK,
                        ) { controller.setLinkFormat(LinkFormat.WIKILINK) }
                    }
                    Text(
                        "読み取りは両記法に対応します。設定はインライン検索・画像挿入時の出力形式に使われます。",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
                SettingsSection("Vault 一覧") {
                    if (state.settings.vaults.isEmpty()) {
                        Text(
                            "登録済みの Vault はありません。",
                            style = MaterialTheme.typography.bodyMedium,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                    } else {
                        val sorted = state.settings.vaults.sortedByDescending { it.lastUsedAt }
                        for (vault in sorted) {
                            Row(
                                modifier = Modifier.fillMaxWidth(),
                                verticalAlignment = Alignment.CenterVertically,
                            ) {
                                Column(modifier = Modifier.weight(1f)) {
                                    Text(vault.name, style = MaterialTheme.typography.titleSmall)
                                    Text(
                                        vault.location,
                                        style = MaterialTheme.typography.bodySmall,
                                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                                    )
                                }
                                TextButton(onClick = { removeCandidate = vault.id }) {
                                    Text("履歴から解除")
                                }
                            }
                        }
                    }
                }
                SettingsSection("認証 / Service Token / バックアップ") {
                    Text(
                        "Cloudflare Access Service Token の安全な保存とバックアップ管理は Phase 2〜3 で追加されます。Phase 1 はローカル Vault クライアントのみで動作します。",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
                SettingsSection("このアプリについて") {
                    Text(
                        "Lapis 0.1.0 / Apache License 2.0\n外部 AI 機能は内蔵していません。ファイルは通常の .md / .excalidraw / assets 構成で保存されます。",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
            }
        }
    }

    val candidate = removeCandidate
    if (candidate != null) {
        val vault = state.settings.vaults.firstOrNull { it.id == candidate }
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
}

@Composable
private fun SettingsSection(title: String, content: @Composable () -> Unit) {
    Surface(
        shape = MaterialTheme.shapes.large,
        color = MaterialTheme.colorScheme.surfaceContainerLow,
        modifier = Modifier.fillMaxWidth(),
    ) {
        Column(
            modifier = Modifier.padding(18.dp),
            verticalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            Text(title, style = MaterialTheme.typography.titleMedium)
            content()
        }
    }
}

@Composable
private fun ChoiceChip(label: String, selected: Boolean, onClick: () -> Unit) {
    Surface(
        shape = MaterialTheme.shapes.small,
        color = if (selected) MaterialTheme.colorScheme.primaryContainer else MaterialTheme.colorScheme.surfaceContainerHigh,
        modifier = Modifier.clickable(onClick = onClick),
    ) {
        Text(
            label,
            style = MaterialTheme.typography.labelLarge,
            color = if (selected) MaterialTheme.colorScheme.onPrimaryContainer else MaterialTheme.colorScheme.onSurface,
            modifier = Modifier.padding(horizontal = 14.dp, vertical = 8.dp),
        )
    }
}
