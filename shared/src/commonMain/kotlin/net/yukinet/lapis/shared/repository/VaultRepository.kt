package net.yukinet.lapis.shared.repository

import net.yukinet.lapis.shared.model.AssetRef
import net.yukinet.lapis.shared.model.NoteContent
import net.yukinet.lapis.shared.model.SearchFilter
import net.yukinet.lapis.shared.model.SearchHit
import net.yukinet.lapis.shared.model.TrashEntry
import net.yukinet.lapis.shared.model.VaultNode
import net.yukinet.lapis.shared.model.VaultRecord
import kotlinx.coroutines.flow.Flow

interface VaultRepository {
    val record: VaultRecord
    val rootName: String

    fun listTree(): Flow<List<VaultNode>>
    suspend fun readNote(nodeId: String): NoteContent
    suspend fun writeNote(nodeId: String, content: String)

    suspend fun createNode(parentId: String?, name: String, type: VaultNodeType): VaultNode
    suspend fun renameOrMove(nodeId: String, newParentId: String?, newName: String): VaultNode
    suspend fun trashNode(nodeId: String)

    suspend fun listTrash(): List<TrashEntry>
    suspend fun restoreNode(trashEntryId: String): VaultNode
    suspend fun deletePermanently(trashEntryId: String)

    fun search(query: String, typeFilter: SearchFilter = SearchFilter.ALL, pathPrefix: String? = null): List<SearchHit>
    suspend fun saveAsset(fileName: String, bytes: ByteArray): AssetRef

    suspend fun refresh()
    fun close()
}

typealias VaultNodeType = net.yukinet.lapis.shared.model.NodeType
