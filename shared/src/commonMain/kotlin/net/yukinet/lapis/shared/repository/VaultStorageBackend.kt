package net.yukinet.lapis.shared.repository

data class StorageEntry(
    val name: String,
    val relativePath: String,
    val isDirectory: Boolean,
    val sizeBytes: Long,
    val lastModified: Long,
    val mimeType: String? = null,
)

/**
 * Low level storage used by LocalVaultRepository.
 * Paths are normalized relative vault paths with a leading slash (e.g. "/notes/a.md").
 * Desktop uses java.nio; Android uses the Storage Access Framework tree URI.
 */
interface VaultStorageBackend {
    val location: String
    val displayName: String

    fun list(relativePath: String): List<StorageEntry>
    fun read(relativePath: String): ByteArray
    fun write(relativePath: String, bytes: ByteArray)
    fun mkdirs(relativePath: String)
    fun delete(relativePath: String)
    fun move(from: String, to: String)
    fun exists(relativePath: String): Boolean
    fun isDirectory(relativePath: String): Boolean
    fun lastModified(relativePath: String): Long
}
