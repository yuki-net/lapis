package net.yukinet.lapis.server

import org.flywaydb.core.Flyway
import org.jetbrains.exposed.sql.Database
import org.jetbrains.exposed.sql.Table

object Nodes : Table("nodes") {
    val path = varchar("path", 1024)
    val parentPath = varchar("parent_path", 1024).nullable()
    val name = varchar("name", 512)
    val nodeType = varchar("node_type", 32)
    val mimeType = varchar("mime_type", 128).nullable()
    val sizeBytes = long("size_bytes").default(0)
    val contentText = text("content_text").nullable()
    val storageKey = varchar("storage_key", 1024).nullable()
    val version = long("version").default(1)
    val updatedAt = long("updated_at")
    val deletedAt = long("deleted_at").nullable()

    override val primaryKey = PrimaryKey(path)
}

fun initDatabase(jdbcUrl: String) {
    Flyway.configure()
        .dataSource(jdbcUrl, null, null)
        .locations("db/migration")
        .load()
        .migrate()
    Database.connect(jdbcUrl, driver = "org.sqlite.JDBC")
}
