package net.yukinet.lapis.shared.app

import net.yukinet.lapis.shared.model.LinkFormat
import net.yukinet.lapis.shared.model.ThemeMode
import net.yukinet.lapis.shared.model.VaultRecord
import net.yukinet.lapis.shared.platform.SettingsStore
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNull
import kotlin.test.assertTrue

class SettingsRepositoryTest {
    private class MemoryStore(var value: String? = null) : SettingsStore {
        override fun read(): String? = value
        override fun write(value: String) {
            this.value = value
        }
    }

    @Test
    fun persistsVaultHistoryThemeAndLinkFormat() {
        val store = MemoryStore()
        val repo = SettingsRepository(store)
        repo.upsertVault(VaultRecord("v1", "One", "/tmp/one", lastUsedAt = 10))
        repo.upsertVault(VaultRecord("v2", "Two", "/tmp/two", lastUsedAt = 20))
        repo.setThemeMode(ThemeMode.DARK)
        repo.setLinkFormat(LinkFormat.WIKILINK)

        val reloaded = SettingsRepository(store)
        assertEquals("v2", reloaded.state.value.activeVaultId)
        assertEquals(2, reloaded.state.value.vaults.size)
        assertEquals(ThemeMode.DARK, reloaded.state.value.themeMode)
        assertEquals(LinkFormat.WIKILINK, reloaded.state.value.linkFormat)

        reloaded.removeVault("v2")
        val reloadedAgain = SettingsRepository(store)
        assertNull(reloadedAgain.state.value.activeVaultId)
        assertTrue(reloadedAgain.state.value.vaults.none { it.id == "v2" })
    }
}
