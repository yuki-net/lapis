CREATE TABLE nodes (
    path TEXT PRIMARY KEY,
    parent_path TEXT,
    name TEXT NOT NULL,
    node_type TEXT NOT NULL,
    mime_type TEXT,
    size_bytes BIGINT NOT NULL DEFAULT 0,
    content_text TEXT,
    storage_key TEXT,
    version BIGINT NOT NULL DEFAULT 1,
    updated_at BIGINT NOT NULL,
    deleted_at BIGINT
);

CREATE INDEX idx_nodes_parent_path ON nodes(parent_path);
CREATE INDEX idx_nodes_deleted_at ON nodes(deleted_at);
