package net.yukinet.lapis.shared.platform

import io.ktor.client.HttpClient
import net.yukinet.lapis.shared.repository.VaultStorageBackend

interface SettingsStore {
    fun read(): String?
    fun write(value: String)
}

expect fun createSettingsStore(): SettingsStore

expect fun createVaultBackend(location: String): VaultStorageBackend

expect fun createRemoteHttpClient(): HttpClient

expect fun normalizeVaultLocation(location: String): String

expect fun defaultVaultName(location: String): String

expect fun currentTimeMillis(): Long
