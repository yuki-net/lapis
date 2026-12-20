package net.yukinet.lapis.shared.app

import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.serialization.json.Json
import net.yukinet.lapis.shared.model.AppSettings
import net.yukinet.lapis.shared.model.LinkFormat
import net.yukinet.lapis.shared.model.ThemeMode
import net.yukinet.lapis.shared.model.VaultRecord
import net.yukinet.lapis.shared.platform.SettingsStore
import net.yukinet.lapis.shared.platform.createSettingsStore

class SettingsRepository(
    private val store: SettingsStore = createSettingsStore(),
) {
    private val json = Json {
        ignoreUnknownKeys = true
        encodeDefaults = true
        prettyPrint = true
    }
    private val _state = MutableStateFlow(load())
    val state: StateFlow<AppSettings> = _state.asStateFlow()

    fun update(transform: (AppSettings) -> AppSettings): AppSettings {
        val next = transform(_state.value)
        _state.value = next
        runCatching { store.write(json.encodeToString(AppSettings.serializer(), next)) }
        return next
    }

    fun upsertVault(record: VaultRecord, makeActive: Boolean = true): AppSettings =
        update { current ->
            val filtered = current.vaults.filterNot { it.id == record.id }
            current.copy(
                vaults = filtered + record,
                activeVaultId = if (makeActive) record.id else current.activeVaultId,
            )
        }

    fun removeVault(id: String): AppSettings = update { current ->
        current.copy(
            vaults = current.vaults.filterNot { it.id == id },
            activeVaultId = if (current.activeVaultId == id) null else current.activeVaultId,
        )
    }

    fun setThemeMode(mode: ThemeMode): AppSettings = update { it.copy(themeMode = mode) }

    fun setLinkFormat(format: LinkFormat): AppSettings = update { it.copy(linkFormat = format) }

    fun setSidebarVisible(visible: Boolean): AppSettings = update { it.copy(sidebarVisible = visible) }

    private fun load(): AppSettings {
        val raw = runCatching { store.read() }.getOrNull()
            ?.removePrefix("\uFEFF")
            ?.trim()
            ?.takeIf { it.isNotEmpty() }
            ?: return AppSettings()
        return runCatching { json.decodeFromString(AppSettings.serializer(), raw) }.getOrDefault(AppSettings())
    }
}
