package net.yukinet.lapis.shared.platform

import io.ktor.client.HttpClient
import io.ktor.client.engine.cio.CIO
import io.ktor.client.plugins.contentnegotiation.ContentNegotiation
import io.ktor.serialization.kotlinx.json.json
import kotlinx.serialization.json.Json
import net.yukinet.lapis.shared.repository.StorageEntry
import net.yukinet.lapis.shared.repository.VaultStorageBackend
import net.yukinet.lapis.shared.model.mimeTypeFor
import java.nio.file.Files
import java.nio.file.Path
import java.nio.file.Paths
import java.nio.file.StandardOpenOption
import java.util.Comparator

private class DesktopSettingsStore : SettingsStore {
    private val file: Path = Paths.get(System.getProperty("user.home"), ".lapis", "settings.json")

    override fun read(): String? =
        runCatching { if (Files.exists(file)) Files.readString(file) else null }.getOrNull()

    override fun write(value: String) {
        runCatching {
            Files.createDirectories(file.parent)
            Files.writeString(file, value)
        }
    }
}

private class DesktopVaultBackend(rawLocation: String) : VaultStorageBackend {
    private val root: Path = Paths.get(rawLocation).toAbsolutePath().normalize()

    override val location: String = root.toString()
    override val displayName: String = root.fileName?.toString() ?: root.toString()

    private fun resolve(relativePath: String): Path {
        val normalized = net.yukinet.lapis.shared.model.normalizeRelativePath(relativePath)
        if (normalized == "/") return root
        val resolved = root.resolve(normalized.removePrefix("/")).normalize()
        if (!resolved.startsWith(root)) throw IllegalArgumentException("Path escapes vault: $relativePath")
        return resolved
    }

    override fun list(relativePath: String): List<StorageEntry> {
        val dir = resolve(relativePath)
        if (!Files.isDirectory(dir)) return emptyList()
        return Files.list(dir).use { stream ->
            stream.map { child ->
                val name = child.fileName.toString()
                val isDir = Files.isDirectory(child)
                val normalizedParent = net.yukinet.lapis.shared.model.normalizeRelativePath(relativePath)
                val childPath = if (normalizedParent == "/") "/$name" else "$normalizedParent/$name"
                StorageEntry(
                    name = name,
                    relativePath = childPath,
                    isDirectory = isDir,
                    sizeBytes = if (isDir) 0L else runCatching { Files.size(child) }.getOrDefault(0L),
                    lastModified = runCatching { Files.getLastModifiedTime(child).toMillis() }.getOrDefault(0L),
                    mimeType = if (isDir) null else mimeTypeFor(name),
                )
            }.toList()
        }
    }

    override fun read(relativePath: String): ByteArray = Files.readAllBytes(resolve(relativePath))

    override fun write(relativePath: String, bytes: ByteArray) {
        val target = resolve(relativePath)
        target.parent?.let { Files.createDirectories(it) }
        Files.write(
            target,
            bytes,
            StandardOpenOption.CREATE,
            StandardOpenOption.TRUNCATE_EXISTING,
            StandardOpenOption.WRITE,
        )
    }

    override fun mkdirs(relativePath: String) {
        Files.createDirectories(resolve(relativePath))
    }

    override fun delete(relativePath: String) {
        val target = resolve(relativePath)
        if (!Files.exists(target)) return
        if (Files.isDirectory(target)) {
            Files.walk(target).use { stream ->
                stream.sorted(Comparator.reverseOrder()).forEach { Files.deleteIfExists(it) }
            }
        } else {
            Files.deleteIfExists(target)
        }
    }

    override fun move(from: String, to: String) {
        val source = resolve(from)
        val target = resolve(to)
        target.parent?.let { Files.createDirectories(it) }
        Files.move(source, target)
    }

    override fun exists(relativePath: String): Boolean = Files.exists(resolve(relativePath))

    override fun isDirectory(relativePath: String): Boolean = Files.isDirectory(resolve(relativePath))

    override fun lastModified(relativePath: String): Long =
        runCatching { Files.getLastModifiedTime(resolve(relativePath)).toMillis() }.getOrDefault(0L)
}

actual fun createSettingsStore(): SettingsStore = DesktopSettingsStore()

actual fun createVaultBackend(location: String): VaultStorageBackend = DesktopVaultBackend(location)

actual fun normalizeVaultLocation(location: String): String =
    Paths.get(location.trim()).toAbsolutePath().normalize().toString()

actual fun defaultVaultName(location: String): String =
    Paths.get(location.trim()).toAbsolutePath().normalize().fileName?.toString() ?: location

actual fun currentTimeMillis(): Long = System.currentTimeMillis()

actual fun createRemoteHttpClient(): HttpClient = HttpClient(CIO) {
    install(ContentNegotiation) {
        json(Json { ignoreUnknownKeys = true })
    }
    install(io.ktor.client.plugins.websocket.WebSockets)
}
