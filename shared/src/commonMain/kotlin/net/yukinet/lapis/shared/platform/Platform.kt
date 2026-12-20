package net.yukinet.lapis.shared.platform

import net.yukinet.lapis.shared.repository.VaultStorageBackend

interface SettingsStore {
    fun read(): String?
    fun write(value: String)
}

expect fun createSettingsStore(): SettingsStore

expect fun createVaultBackend(location: String): VaultStorageBackend

expect fun normalizeVaultLocation(location: String): String

expect fun defaultVaultName(location: String): String

expect fun currentTimeMillis(): Long
