package net.yukinet.lapis.shared.platform

import android.content.Context
import android.net.Uri
import androidx.documentfile.provider.DocumentFile
import io.ktor.client.HttpClient
import io.ktor.client.engine.okhttp.OkHttp
import io.ktor.client.plugins.contentnegotiation.ContentNegotiation
import io.ktor.serialization.kotlinx.json.json
import kotlinx.serialization.json.Json
import net.yukinet.lapis.shared.model.mimeTypeFor
import net.yukinet.lapis.shared.model.normalizeRelativePath
import net.yukinet.lapis.shared.repository.StorageEntry
import net.yukinet.lapis.shared.repository.VaultStorageBackend
import java.io.ByteArrayOutputStream

object LapisAndroid {
    @Volatile
    private var appContext: Context? = null

    fun init(context: Context) {
        appContext = context.applicationContext
    }

    fun requireContext(): Context =
        appContext ?: throw IllegalStateException("LapisAndroid.init(context) must be called first")
}

private class AndroidSettingsStore : SettingsStore {
    private val prefs = LapisAndroid.requireContext()
        .getSharedPreferences("lapis_settings", Context.MODE_PRIVATE)

    override fun read(): String? = prefs.getString("json", null)

    override fun write(value: String) {
        prefs.edit().putString("json", value).apply()
    }
}

private class AndroidVaultBackend(private val uriString: String) : VaultStorageBackend {
    private val context = LapisAndroid.requireContext()
    private val tree: DocumentFile = DocumentFile.fromTreeUri(context, Uri.parse(uriString))
        ?: throw IllegalArgumentException("Cannot open folder URI: $uriString")

    override val location: String = uriString
    override val displayName: String = tree.name ?: Uri.parse(uriString).lastPathSegment ?: "Vault"

    private fun segments(relativePath: String): List<String> =
        normalizeRelativePath(relativePath).trim('/').split('/').filter { it.isNotEmpty() }

    private fun findDirectory(relativePath: String, create: Boolean): DocumentFile? {
        var current: DocumentFile = tree
        for (segment in segments(relativePath)) {
            val existing = current.findFile(segment)
            current = when {
                existing != null && existing.isDirectory -> existing
                existing == null && create -> current.createDirectory(segment)
                    ?: return null
                else -> return null
            }
        }
        return current
    }

    private fun findDocument(relativePath: String): DocumentFile? {
        val parts = segments(relativePath)
        if (parts.isEmpty()) return tree
        val parent = findDirectory(parts.dropLast(1).joinToString("/"), create = false) ?: return null
        return parent.findFile(parts.last())
    }

    override fun list(relativePath: String): List<StorageEntry> {
        val dir = findDirectory(relativePath, create = false) ?: return emptyList()
        val parent = normalizeRelativePath(relativePath)
        return dir.listFiles().map { child ->
            val name = child.name ?: return@map null
            val childPath = if (parent == "/") "/$name" else "$parent/$name"
            val isDir = child.isDirectory
            StorageEntry(
                name = name,
                relativePath = childPath,
                isDirectory = isDir,
                sizeBytes = if (isDir) 0L else child.length().coerceAtLeast(0L),
                lastModified = child.lastModified(),
                mimeType = if (isDir) null else child.type ?: mimeTypeFor(name),
            )
        }.filterNotNull()
    }

    override fun read(relativePath: String): ByteArray {
        val doc = findDocument(relativePath) ?: throw java.io.FileNotFoundException(relativePath)
        return context.contentResolver.openInputStream(doc.uri)?.use { input ->
            val out = ByteArrayOutputStream()
            input.copyTo(out)
            out.toByteArray()
        } ?: throw java.io.FileNotFoundException(relativePath)
    }

    override fun write(relativePath: String, bytes: ByteArray) {
        val normalized = normalizeRelativePath(relativePath)
        val parts = segments(normalized)
        require(parts.isNotEmpty()) { "Cannot write to vault root" }
        val parentPath = parts.dropLast(1).joinToString("/")
        val parent = findDirectory(parentPath, create = true)
            ?: throw IllegalStateException("Cannot create parent for $relativePath")
        val name = parts.last()
        val target = parent.findFile(name) ?: parent.createFile(mimeTypeFor(name), name)
            ?: throw IllegalStateException("Cannot create file $relativePath")
        context.contentResolver.openOutputStream(target.uri, "wt")?.use { out ->
            out.write(bytes)
        } ?: throw java.io.FileNotFoundException(relativePath)
    }

    override fun mkdirs(relativePath: String) {
        findDirectory(relativePath, create = true)
    }

    override fun delete(relativePath: String) {
        val doc = findDocument(relativePath) ?: return
        doc.delete()
    }

    override fun move(from: String, to: String) {
        val source = findDocument(from) ?: throw java.io.FileNotFoundException(from)
        val targetNormalized = normalizeRelativePath(to)
        val parts = segments(targetNormalized)
        require(parts.isNotEmpty()) { "Cannot move to vault root" }
        val targetParent = findDirectory(parts.dropLast(1).joinToString("/"), create = true)
            ?: throw IllegalStateException("Cannot create parent for $to")
        val targetName = parts.last()
        copyRecursive(source, targetParent, targetName)
        source.delete()
    }

    private fun copyRecursive(source: DocumentFile, targetParent: DocumentFile, targetName: String) {
        if (source.isDirectory) {
            val newDir = targetParent.findFile(targetName) ?: targetParent.createDirectory(targetName)
                ?: throw IllegalStateException("Cannot create directory $targetName")
            for (child in source.listFiles()) {
                val name = child.name ?: continue
                copyRecursive(child, newDir, name)
            }
        } else {
            val existing = targetParent.findFile(targetName)
            val newFile = existing ?: targetParent.createFile(source.type ?: mimeTypeFor(targetName), targetName)
                ?: throw IllegalStateException("Cannot create file $targetName")
            context.contentResolver.openInputStream(source.uri)?.use { input ->
                context.contentResolver.openOutputStream(newFile.uri, "wt")?.use { output ->
                    input.copyTo(output)
                }
            }
        }
    }

    override fun exists(relativePath: String): Boolean = findDocument(relativePath) != null

    override fun isDirectory(relativePath: String): Boolean = findDocument(relativePath)?.isDirectory == true

    override fun lastModified(relativePath: String): Long = findDocument(relativePath)?.lastModified() ?: 0L
}

actual fun createSettingsStore(): SettingsStore = AndroidSettingsStore()

actual fun createVaultBackend(location: String): VaultStorageBackend = AndroidVaultBackend(location)

actual fun normalizeVaultLocation(location: String): String = location.trim()

actual fun defaultVaultName(location: String): String {
    val context = runCatching { LapisAndroid.requireContext() }.getOrNull() ?: return "Vault"
    val uri = Uri.parse(location)
    return runCatching {
        DocumentFile.fromTreeUri(context, uri)?.name
    }.getOrNull() ?: uri.lastPathSegment ?: "Vault"
}

actual fun currentTimeMillis(): Long = System.currentTimeMillis()

actual fun createRemoteHttpClient(): HttpClient = HttpClient(OkHttp) {
    install(ContentNegotiation) {
        json(Json { ignoreUnknownKeys = true })
    }
    install(io.ktor.client.plugins.websocket.WebSockets)
}
