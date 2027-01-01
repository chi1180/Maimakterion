use super::*;

impl SearchIndex {
    /// Opens the database for writing (the indexer worker).
    pub fn open(path: &Path) -> rusqlite::Result<Self> {
        register_extension();
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let conn = Connection::open(path)?;
        Self::from_connection(conn, true)
    }

    /// Opens the database for reading (the search worker). It never clears the
    /// index, so it can run alongside the writer.
    pub fn open_reader(path: &Path) -> rusqlite::Result<Self> {
        register_extension();
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let conn = Connection::open(path)?;
        Self::from_connection(conn, false)
    }

    #[cfg(test)]
    pub fn open_in_memory() -> rusqlite::Result<Self> {
        register_extension();
        Self::from_connection(Connection::open_in_memory()?, true)
    }

    fn from_connection(conn: Connection, reset_on_model_change: bool) -> rusqlite::Result<Self> {
        let mut index = Self { conn };
        index.init(reset_on_model_change)?;
        Ok(index)
    }

    fn init(&mut self, reset_on_model_change: bool) -> rusqlite::Result<()> {
        self.conn.execute_batch(&format!(
            "PRAGMA journal_mode = WAL;
             PRAGMA busy_timeout = 5000;
             CREATE TABLE IF NOT EXISTS meta (
                 key TEXT PRIMARY KEY,
                 value TEXT NOT NULL
             );
             CREATE TABLE IF NOT EXISTS conversations_indexed (
                 conversation_id TEXT PRIMARY KEY,
                 updated_at INTEGER NOT NULL
             );
             CREATE TABLE IF NOT EXISTS message_index (
                 conversation_id TEXT NOT NULL,
                 message_index INTEGER NOT NULL,
                 content_hash INTEGER NOT NULL,
                 PRIMARY KEY (conversation_id, message_index)
             );
             CREATE TABLE IF NOT EXISTS chunks (
                 id INTEGER PRIMARY KEY AUTOINCREMENT,
                 conversation_id TEXT NOT NULL,
                 message_index INTEGER NOT NULL,
                 role TEXT NOT NULL,
                 chunk_index INTEGER NOT NULL,
                 text TEXT NOT NULL
             );
             CREATE INDEX IF NOT EXISTS chunks_by_message
                 ON chunks(conversation_id, message_index);
             CREATE VIRTUAL TABLE IF NOT EXISTS chunk_vectors USING vec0(
                 chunk_id INTEGER PRIMARY KEY,
                 embedding float[{EMBED_DIM}] distance_metric=cosine
             );
             CREATE VIRTUAL TABLE IF NOT EXISTS chunks_fts USING fts5(text);"
        ))?;

        // A different embedding model means every stored vector is stale. Only
        // the writer clears the index; a reader must never wipe it.
        let stored: Option<String> = self
            .conn
            .query_row("SELECT value FROM meta WHERE key = 'model'", [], |row| {
                row.get(0)
            })
            .optional()?;
        if reset_on_model_change && stored.as_deref() != Some(EMBED_MODEL) {
            self.conn.execute_batch(
                "DELETE FROM chunk_vectors;
                 DELETE FROM chunks;
                 DELETE FROM chunks_fts;
                 DELETE FROM message_index;
                 DELETE FROM conversations_indexed;",
            )?;
            self.conn.execute(
                "INSERT INTO meta(key, value) VALUES('model', ?1)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                [EMBED_MODEL],
            )?;
        }
        Ok(())
    }

    /// Chunks currently in the index.
    pub fn chunk_count(&self) -> rusqlite::Result<u64> {
        self.conn
            .query_row("SELECT count(*) FROM chunks", [], |row| {
                row.get::<_, i64>(0).map(|value| value as u64)
            })
    }

    /// When this conversation was last indexed, for the fast reconcile path.
    pub fn indexed_at(&self, conversation_id: &str) -> rusqlite::Result<Option<u64>> {
        self.conn
            .query_row(
                "SELECT updated_at FROM conversations_indexed WHERE conversation_id = ?1",
                [conversation_id],
                |row| row.get::<_, i64>(0).map(|value| value as u64),
            )
            .optional()
    }

    /// Records that a conversation is up to date even when nothing changed.
    pub fn mark_indexed(&mut self, conversation_id: &str, updated_at: u64) -> rusqlite::Result<()> {
        self.conn.execute(
            "INSERT INTO conversations_indexed(conversation_id, updated_at) VALUES(?1, ?2)
             ON CONFLICT(conversation_id) DO UPDATE SET updated_at = excluded.updated_at",
            params![conversation_id, updated_at as i64],
        )?;
        Ok(())
    }

}
