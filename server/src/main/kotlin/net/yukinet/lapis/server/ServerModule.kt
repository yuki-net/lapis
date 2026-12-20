package net.yukinet.lapis.server

import io.ktor.http.ContentType
import io.ktor.http.HttpStatusCode
import io.ktor.serialization.kotlinx.json.json
import io.ktor.server.application.Application
import io.ktor.server.application.ApplicationCall
import io.ktor.server.application.ApplicationStopping
import io.ktor.server.application.install
import io.ktor.server.plugins.contentnegotiation.ContentNegotiation
import io.ktor.server.plugins.statuspages.StatusPages
import io.ktor.server.request.receive
import io.ktor.server.response.respond
import io.ktor.server.response.respondBytes
import io.ktor.server.response.respondText
import io.ktor.server.routing.delete
import io.ktor.server.routing.get
import io.ktor.server.routing.patch
import io.ktor.server.routing.post
import io.ktor.server.routing.put
import io.ktor.server.routing.route
import io.ktor.server.routing.routing
import io.ktor.server.websocket.WebSockets
import io.ktor.server.websocket.webSocket
import io.ktor.websocket.CloseReason
import io.ktor.websocket.close
import kotlinx.coroutines.runBlocking
import kotlinx.serialization.json.Json
import net.yukinet.lapis.shared.model.NodeType
import net.yukinet.lapis.shared.model.normalizeRelativePath
import net.yukinet.lapis.shared.remote.AssetUploadResponse
import net.yukinet.lapis.shared.remote.CreateNodeRequest
import net.yukinet.lapis.shared.remote.NoteResponse
import net.yukinet.lapis.shared.remote.RenameRequest
import net.yukinet.lapis.shared.remote.SearchResponse
import net.yukinet.lapis.shared.remote.TreeResponse
import net.yukinet.lapis.shared.remote.WriteContentRequest

fun Application.module(config: ServerConfig) {
    initDatabase(config.databaseUrl)
    val service = NodeService(LocalStorageProvider(config.storageDir))
    val hub = RealtimeHub(service)

    install(ContentNegotiation) {
        json(Json { ignoreUnknownKeys = true })
    }
    install(WebSockets)
    install(StatusPages) {
        exception<IllegalArgumentException> { call, cause ->
            call.respondText(cause.message ?: "Bad request", ContentType.Text.Plain, HttpStatusCode.BadRequest)
        }
        exception<NoSuchElementException> { call, cause ->
            call.respondText(cause.message ?: "Not found", ContentType.Text.Plain, HttpStatusCode.NotFound)
        }
        exception<Throwable> { call, cause ->
            call.respondText(cause.message ?: "Internal error", ContentType.Text.Plain, HttpStatusCode.InternalServerError)
        }
    }
    routing {
        get("/healthz") {
            call.respondText("ok")
        }
        route("/api/v1") {
            get("/nodes/tree") {
                call.respond(TreeResponse(service.listTree()))
            }
            get("/nodes/node") {
                val path = pathParam(call)
                val node = service.getNode(path)
                if (node.type == NodeType.ASSET) {
                    throw IllegalArgumentException("Use GET /api/v1/assets/file for assets")
                }
                call.respond(NoteResponse(node, service.getContent(path)))
            }
            put("/nodes/node") {
                val path = pathParam(call)
                val request = call.receive<WriteContentRequest>()
                if (hub.hasDoc(path)) {
                    hub.applyExternalWrite(path, request.content)
                    call.respond(service.getNode(path))
                } else {
                    call.respond(service.writeContent(path, request.content))
                }
            }
            post("/nodes") {
                val request = call.receive<CreateNodeRequest>()
                call.respond(HttpStatusCode.Created, service.createNode(request.parentPath, request.name, request.type))
            }
            patch("/nodes/node") {
                val path = pathParam(call)
                val request = call.receive<RenameRequest>()
                call.respond(service.renameOrMove(path, request.newParentPath, request.newName))
            }
            delete("/nodes/node") {
                val path = pathParam(call)
                if (call.request.queryParameters["permanent"] == "true") {
                    service.deletePermanently(path)
                } else {
                    service.trash(path)
                }
                call.respond(HttpStatusCode.NoContent)
            }
            get("/nodes/trash") {
                call.respond(service.listTrash())
            }
            post("/nodes/restore") {
                call.respond(service.restore(pathParam(call)))
            }
            get("/search") {
                val query = call.request.queryParameters["q"].orEmpty()
                val type = call.request.queryParameters["type"]?.let {
                    runCatching { NodeType.valueOf(it) }.getOrNull()
                }
                val prefix = call.request.queryParameters["pathPrefix"]
                call.respond(SearchResponse(service.search(query, type, prefix)))
            }
            post("/assets/upload") {
                val name = call.request.queryParameters["name"] ?: "image.png"
                val bytes = call.receive<ByteArray>()
                call.respond(HttpStatusCode.Created, AssetUploadResponse(service.saveAsset(name, bytes)))
            }
            get("/assets/file") {
                val (bytes, mime) = service.readAsset(pathParam(call))
                call.respondBytes(bytes, ContentType.parse(mime))
            }
            webSocket("/ws/nodes") {
                val raw = call.request.queryParameters["path"]
                val node = raw?.let { runCatching { service.getNode(normalizeRelativePath(it)) }.getOrNull() }
                if (raw == null || node == null || node.type != NodeType.MD) {
                    close(CloseReason(CloseReason.Codes.VIOLATED_POLICY, "realtime sync is for existing .md notes"))
                    return@webSocket
                }
                hub.handle(this, normalizeRelativePath(raw))
            }
        }
    }

    monitor.subscribe(ApplicationStopping) {
        runBlocking {
            hub.flushAll()
            hub.close()
        }
    }
}

private fun pathParam(call: ApplicationCall): String {
    val raw = call.request.queryParameters["path"]
        ?: throw IllegalArgumentException("query parameter 'path' is required")
    return normalizeRelativePath(raw)
}
