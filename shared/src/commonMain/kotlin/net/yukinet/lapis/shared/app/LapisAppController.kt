package net.yukinet.lapis.shared.app

import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharedFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.launch
import net.yukinet.lapis.shared.model.AssetRef
import net.yukinet.lapis.shared.model.LinkFormat
import net.yukinet.lapis.shared.model.NodeType
import net.yukinet.lapis.shared.model.NoteContent
import net.yukinet.lapis.shared.model.SearchFilter
import net.yukinet.lapis.shared.model.SearchHit
import net.yukinet.lapis.shared.model.ThemeMode
import net.yukinet.lapis.shared.model.TrashEntry
import net.yukinet.lapis.shared.model.VaultKind
import net.yukinet.lapis.shared.model.VaultNode
import net.yukinet.lapis.shared.model.VaultRecord
import net.yukinet.lapis.shared.model.normalizeRemoteUrl
import net.yukinet.lapis.shared.platform.SettingsStore
import net.yukinet.lapis.shared.platform.createSettingsStore
import net.yukinet.lapis.shared.platform.createVaultBackend
import net.yukinet.lapis.shared.platform.currentTimeMillis
import net.yukinet.lapis.shared.platform.defaultVaultName
import net.yukinet.lapis.shared.platform.normalizeVaultLocation
import net.yukinet.lapis.shared.repository.LocalVaultRepository
import net.yukinet.lapis.shared.repository.RemoteTextUpdate
import net.yukinet.lapis.shared.repository.RemoteVaultRepository
import net.yukinet.lapis.shared.repository.VaultRepository
import net.yukinet.lapis.shared.repository.VaultStorageBackend

data class LapisUiState(
    val settings: net.yukinet.lapis.shared.model.AppSettings = net.yukinet.lapis.shared.model.AppSettings(),
    val activeVault: VaultRecord? = null,
    val tree: List<VaultNode> = emptyList(),
    val trash: List<TrashEntry> = emptyList(),
    val loading: Boolean = true,
    val error: String? = null,
)

class LapisAppController(
    settingsStore: SettingsStore = createSettingsStore(),
    private val backendFactory: (String) -> VaultStorageBackend = ::createVaultBackend,
) {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
    private val settingsRepository = SettingsRepository(settingsStore)
    private val _state = MutableStateFlow(LapisUiState(settings = settingsRepository.state.value))
    val state: StateFlow<LapisUiState> = _state.asStateFlow()

    var activeRepository: VaultRepository? = null
        private set

    private var treeJob: Job? = null

    init {
        restoreActiveVault()
    }

    private fun restoreActiveVault() {
        val settings = settingsRepository.state.value
        val activeId = settings.activeVaultId
        val record = settings.vaults.firstOrNull { it.id == activeId }
        if (record == null) {
            _state.value = _state.value.copy(loading = false)
            return
        }
        scope.launch {
            openVaultInternal(record)
            _state.value = _state.value.copy(loading = false)
        }
    }

    fun registerLocalVault(location: String, displayName: String? = null): Unit {
        val normalized = runCatching { normalizeVaultLocation(location) }.getOrElse { location }
        val now = currentTimeMillis()
        val existing = settingsRepository.state.value.vaults.firstOrNull { it.id == normalized }
        val name = displayName?.takeIf { it.isNotBlank() }
            ?: existing?.name
            ?: runCatching { defaultVaultName(normalized) }.getOrElse { "Vault" }
        val record = VaultRecord(
            id = normalized,
            name = name,
            location = normalized,
            kind = VaultKind.LOCAL,
            lastUsedAt = now,
        )
        val updated = settingsRepository.upsertVault(record, makeActive = true)
        _state.value = _state.value.copy(settings = updated)
        scope.launch {
            openVaultInternal(record)
        }
    }

    fun registerRemoteVault(location: String, displayName: String? = null) {
        if (location.isBlank()) {
            reportError("サーバーURLを入力してください")
            return
        }
        val normalized = normalizeRemoteUrl(location)
        val now = currentTimeMillis()
        val existing = settingsRepository.state.value.vaults.firstOrNull { it.id == normalized }
        val name = displayName?.takeIf { it.isNotBlank() }
            ?: existing?.name
            ?: normalized.substringAfter("://").substringBefore('/').ifBlank { "Server" }
        val record = VaultRecord(
            id = normalized,
            name = name,
            location = normalized,
            kind = VaultKind.REMOTE,
            lastUsedAt = now,
        )
        val updated = settingsRepository.upsertVault(record, makeActive = true)
        _state.value = _state.value.copy(settings = updated)
        scope.launch {
            openVaultInternal(record)
        }
    }

    fun selectVault(vaultId: String) {
        val record = settingsRepository.state.value.vaults.firstOrNull { it.id == vaultId } ?: return
        val touched = record.copy(lastUsedAt = currentTimeMillis())
        val updated = settingsRepository.upsertVault(touched, makeActive = true)
        _state.value = _state.value.copy(settings = updated)
        scope.launch {
            openVaultInternal(touched)
        }
    }

    fun leaveVault() {
        treeJob?.cancel()
        treeJob = null
        activeRepository?.close()
        activeRepository = null
        val updated = settingsRepository.update { it.copy(activeVaultId = null) }
        _state.value = _state.value.copy(
            settings = updated,
            activeVault = null,
            tree = emptyList(),
            trash = emptyList(),
            error = null,
        )
    }

    fun removeVaultFromHistory(vaultId: String) {
        if (activeRepository?.record?.id == vaultId) {
            treeJob?.cancel()
            treeJob = null
            activeRepository?.close()
            activeRepository = null
        }
        val updated = settingsRepository.removeVault(vaultId)
        val active = updated.vaults.firstOrNull { it.id == updated.activeVaultId }
        _state.value = _state.value.copy(
            settings = updated,
            activeVault = active,
            tree = if (active == null) emptyList() else _state.value.tree,
            trash = if (active == null) emptyList() else _state.value.trash,
        )
    }

    fun setThemeMode(mode: ThemeMode) {
        val updated = settingsRepository.setThemeMode(mode)
        _state.value = _state.value.copy(settings = updated)
    }

    fun setLinkFormat(format: LinkFormat) {
        val updated = settingsRepository.setLinkFormat(format)
        _state.value = _state.value.copy(settings = updated)
    }

    fun setSidebarVisible(visible: Boolean) {
        val updated = settingsRepository.setSidebarVisible(visible)
        _state.value = _state.value.copy(settings = updated)
    }

    fun clearError() {
        _state.value = _state.value.copy(error = null)
    }

    fun reportError(message: String) {
        _state.value = _state.value.copy(error = message)
    }

    suspend fun createNode(parentId: String?, name: String, type: NodeType): VaultNode? = guard {
        activeRepository?.createNode(parentId, name, type)
    }

    suspend fun renameOrMove(nodeId: String, newParentId: String?, newName: String): VaultNode? = guard {
        activeRepository?.renameOrMove(nodeId, newParentId, newName)
    }

    suspend fun trashNode(nodeId: String): Boolean = guardBoolean {
        activeRepository?.trashNode(nodeId)
        refreshTrash()
        true
    }

    suspend fun restoreNode(trashEntryId: String): VaultNode? = guard {
        val node = activeRepository?.restoreNode(trashEntryId)
        refreshTrash()
        node
    }

    suspend fun deletePermanently(trashEntryId: String): Boolean = guardBoolean {
        activeRepository?.deletePermanently(trashEntryId)
        refreshTrash()
        true
    }

    suspend fun readNote(nodeId: String): NoteContent? = guard {
        activeRepository?.readNote(nodeId)
    }

    suspend fun writeNote(nodeId: String, content: String): Boolean = guardBoolean {
        val repo = activeRepository ?: return@guardBoolean false
        repo.writeNote(nodeId, content)
        true
    }

    suspend fun saveAsset(fileName: String, bytes: ByteArray): AssetRef? = guard {
        activeRepository?.saveAsset(fileName, bytes)
    }

    fun writeNoteAsync(nodeId: String, content: String) {
        val repository = activeRepository ?: return
        scope.launch {
            runCatching { repository.writeNote(nodeId, content) }
                .onFailure { e ->
                    if (e !is CancellationException) {
                        _state.value = _state.value.copy(error = e.message ?: "保存に失敗しました")
                    }
                }
        }
    }

    fun leaveVaultAfterSave(nodeId: String?, content: String, dirty: Boolean) {
        val repository = activeRepository
        val settings = settingsRepository.update { it.copy(activeVaultId = null) }
        scope.launch {
            if (dirty && nodeId != null && repository != null) {
                runCatching { repository.writeNote(nodeId, content) }
            }
            treeJob?.cancel()
            treeJob = null
            activeRepository?.close()
            activeRepository = null
            _state.value = _state.value.copy(
                settings = settings,
                activeVault = null,
                tree = emptyList(),
                trash = emptyList(),
                error = null,
            )
        }
    }

    suspend fun refresh() = guard {
        activeRepository?.refresh()
        refreshTrash()
    }

    fun search(query: String, typeFilter: SearchFilter = SearchFilter.ALL, pathPrefix: String? = null): List<SearchHit> =
        activeRepository?.search(query, typeFilter, pathPrefix).orEmpty()

    /** Remote realtime text updates for the currently open note (null for local vaults). */
    fun remoteTextUpdates(): SharedFlow<RemoteTextUpdate>? =
        (activeRepository as? RemoteVaultRepository)?.remoteTextUpdates

    private suspend fun refreshTrash() {
        val repo = activeRepository ?: return
        val trash = runCatching { repo.listTrash() }.getOrDefault(emptyList())
        _state.value = _state.value.copy(trash = trash)
    }

    private suspend fun openVaultInternal(record: VaultRecord) {
        treeJob?.cancel()
        treeJob = null
        activeRepository?.close()
        activeRepository = null
        _state.value = _state.value.copy(loading = true, error = null)
        try {
            val repository: VaultRepository
            val initialTree: List<VaultNode>
            when (record.kind) {
                VaultKind.LOCAL -> {
                    val local = LocalVaultRepository(
                        record = record,
                        backend = backendFactory(record.location),
                    )
                    repository = local
                    initialTree = local.treeState.value
                }
                VaultKind.REMOTE -> {
                    val remote = RemoteVaultRepository(record = record)
                    remote.refresh()
                    repository = remote
                    initialTree = remote.treeState.value
                }
            }
            activeRepository = repository
            _state.value = _state.value.copy(
                activeVault = record,
                tree = initialTree,
                loading = false,
            )
            treeJob = scope.launch {
                repository.listTree().collect { nodes ->
                    _state.value = _state.value.copy(tree = nodes)
                }
            }
            refreshTrash()
        } catch (e: CancellationException) {
            throw e
        } catch (e: Throwable) {
            activeRepository = null
            _state.value = _state.value.copy(
                activeVault = null,
                tree = emptyList(),
                trash = emptyList(),
                loading = false,
                error = e.message ?: "Vault を開けませんでした",
            )
        }
    }

    private suspend fun <T> guard(block: suspend () -> T?): T? {
        return try {
            block()
        } catch (e: CancellationException) {
            throw e
        } catch (e: Throwable) {
            _state.value = _state.value.copy(error = e.message ?: "操作に失敗しました")
            null
        }
    }

    private suspend fun guardBoolean(block: suspend () -> Boolean): Boolean {
        return try {
            block()
        } catch (e: CancellationException) {
            throw e
        } catch (e: Throwable) {
            _state.value = _state.value.copy(error = e.message ?: "操作に失敗しました")
            false
        }
    }

    fun close() {
        treeJob?.cancel()
        activeRepository?.close()
        activeRepository = null
        scope.cancel()
    }
}
