package net.yukinet.lapis.server

import io.ktor.server.cio.CIO
import io.ktor.server.engine.embeddedServer
import java.io.File

data class ServerConfig(
    val port: Int = 8080,
    val databaseUrl: String = "jdbc:sqlite:./data/lapis.sqlite",
    val storageDir: String = "./uploads",
)

fun main() {
    val config = ServerConfig(
        port = System.getenv("LAPIS_PORT")?.toIntOrNull() ?: 8080,
        databaseUrl = System.getenv("LAPIS_DATABASE_URL") ?: "jdbc:sqlite:./data/lapis.sqlite",
        storageDir = System.getenv("LAPIS_STORAGE_LOCAL_DIR") ?: "./uploads",
    )
    ensureSqliteParentDir(config.databaseUrl)
    embeddedServer(CIO, port = config.port) {
        module(config)
    }.start(wait = true)
}

private fun ensureSqliteParentDir(jdbcUrl: String) {
    val prefix = "jdbc:sqlite:"
    if (!jdbcUrl.startsWith(prefix)) return
    val path = jdbcUrl.removePrefix(prefix)
    if (path == ":memory:" || path.startsWith("file:")) return
    File(path).absoluteFile.parentFile?.mkdirs()
}
