package net.yukinet.lapis.shared.remote

import kotlinx.serialization.Serializable
import net.yukinet.lapis.shared.model.AssetRef
import net.yukinet.lapis.shared.model.NodeType
import net.yukinet.lapis.shared.model.SearchHit
import net.yukinet.lapis.shared.model.VaultNode

@Serializable
data class TreeResponse(
    val nodes: List<VaultNode>,
)

@Serializable
data class NoteResponse(
    val node: VaultNode,
    val text: String? = null,
)

@Serializable
data class WriteContentRequest(
    val content: String,
)

@Serializable
data class CreateNodeRequest(
    val parentPath: String? = null,
    val name: String,
    val type: NodeType,
)

@Serializable
data class RenameRequest(
    val newParentPath: String? = null,
    val newName: String,
)

@Serializable
data class SearchResponse(
    val hits: List<SearchHit>,
)

@Serializable
data class AssetUploadResponse(
    val ref: AssetRef,
)
