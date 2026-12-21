//! Semantic search over every conversation.
//!
//! Conversations are split into chunks and embedded with Ollama's
//! `nomic-embed-text` model. The chunks, their vectors and a full-text index
//! live in a single SQLite file under `$XDG_DATA_HOME/maimakterion/search.db`,
//! so the whole corpus never has to sit in memory: `sqlite-vec`'s `vec0`
//! table answers nearest-neighbour queries on disk and FTS5 adds keyword
//! matching for exact names and identifiers.
//!
//! Two worker threads own their own connections: a writer that embeds and
//! stores conversations, and a reader that answers searches so a long rebuild
//! never makes a query wait. The UI hands them commands over `async_channel`s
//! and receives progress and results the same way, so no SQLite handle is ever
//! shared between threads.

use crate::store::{Conversation, StoredMessage};
use rusqlite::{Connection, OptionalExtension, params};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Once};
use text_splitter::{ChunkConfig, TextSplitter};

/// Ollama embedding model. `nomic-embed-text` is trained with the task
/// prefixes applied below; without them retrieval quality drops noticeably.
pub const EMBED_MODEL: &str = "nomic-embed-text:latest";
/// Output width of `nomic-embed-text`. Changing the model means changing this
/// and rebuilding the index.
pub const EMBED_DIM: usize = 768;

const DOC_PREFIX: &str = "search_document: ";
const QUERY_PREFIX: &str = "search_query: ";

/// Chunk sizes in characters. The model accepts 8192 tokens, but short chunks
/// retrieve better; the overlap keeps sentences that straddle a boundary
/// findable from both sides.
const MIN_CHUNK_CHARS: usize = 400;
const MAX_CHUNK_CHARS: usize = 1200;
const CHUNK_OVERLAP_CHARS: usize = 100;

/// How many chunks are sent to Ollama in one `/api/embed` call.
const EMBED_BATCH: usize = 32;
/// Candidates each half of the hybrid search contributes before fusion.
const CANDIDATES: usize = 40;
/// Reciprocal-rank-fusion constant; 60 is the value from the original paper.
const RRF_K: f32 = 60.0;
/// Longest snippet shown in the results list.
const SNIPPET_CHARS: usize = 240;

/// One search result: a chunk of a message, with the conversation and message
/// position needed to jump to it.
#[derive(Clone, Debug)]
pub struct Hit {
    pub conversation_id: String,
    pub message_index: usize,
    pub role: String,
    pub snippet: String,
    /// How close the query embedding is to this chunk, 0–100.
    pub score: f32,
}

/// Raw row read back from SQLite before the snippet is cut.
struct RawHit {
    id: i64,
    conversation_id: String,
    message_index: usize,
    role: String,
    text: String,
}

/// One message that needs (re)embedding, with its chunks already split.
pub struct PendingMessage {
    pub index: usize,
    pub role: String,
    pub hash: i64,
    pub chunks: Vec<String>,
}

/// What an incremental index pass has to do for one conversation.
pub struct IndexPlan {
    pub pending: Vec<PendingMessage>,
    /// Message indices whose chunks must be dropped (edited or removed).
    pub removed: Vec<usize>,
}

impl IndexPlan {
    pub fn chunk_count(&self) -> usize {
        self.pending
            .iter()
            .map(|message| message.chunks.len())
            .sum()
    }

    pub fn is_empty(&self) -> bool {
        self.pending.is_empty() && self.removed.is_empty()
    }
}

/// Register `sqlite-vec` with SQLite exactly once for the process. It must run
/// before the first connection is opened.
fn register_extension() {
    // The C entrypoint has SQLite's extension signature, but
    // `sqlite3_auto_extension` takes it as a bare function pointer, so the
    // signature is spelled out here instead of transmuting blindly.
    type AutoExtension = unsafe extern "C" fn(
        db: *mut rusqlite::ffi::sqlite3,
        error: *mut *mut std::os::raw::c_char,
        api: *const rusqlite::ffi::sqlite3_api_routines,
    ) -> std::os::raw::c_int;

    static REGISTER: Once = Once::new();
    REGISTER.call_once(|| unsafe {
        let init: AutoExtension = std::mem::transmute(sqlite_vec::sqlite3_vec_init as *const ());
        rusqlite::ffi::sqlite3_auto_extension(Some(init));
    });
}

/// The database file shared by the whole app.
pub fn database_path() -> PathBuf {
    gtk4::glib::user_data_dir()
        .join("maimakterion")
        .join("search.db")
}

/// A connection to the search database. It is `Send` but not `Sync`, so it is
/// meant to live on the indexer worker thread.
pub struct SearchIndex {
    conn: Connection,
}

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

    /// Works out which messages need embedding and which chunks must go,
    /// without touching Ollama. Only messages whose text changed are re-embedded.
    pub fn plan(&self, conversation: &Conversation) -> rusqlite::Result<IndexPlan> {
        let existing: HashMap<usize, i64> = {
            let mut statement = self.conn.prepare(
                "SELECT message_index, content_hash FROM message_index WHERE conversation_id = ?1",
            )?;
            let rows = statement.query_map([&conversation.id], |row| {
                Ok((row.get::<_, i64>(0)? as usize, row.get::<_, i64>(1)?))
            })?;
            rows.collect::<rusqlite::Result<_>>()?
        };

        let mut pending = Vec::new();
        let mut removed = Vec::new();
        for (index, message) in conversation.messages.iter().enumerate() {
            let text = indexable_text(message);
            // Unchanged messages are skipped before any chunking work.
            let hash = content_hash(&text);
            if existing.get(&index) == Some(&hash) {
                continue;
            }
            let chunks = chunk_text(&text);
            if chunks.is_empty() {
                if existing.contains_key(&index) {
                    removed.push(index);
                }
                continue;
            }
            pending.push(PendingMessage {
                index,
                role: message.role.clone(),
                hash,
                chunks,
            });
        }
        // Messages that no longer exist (edit prompt truncates the log).
        for index in existing.keys() {
            if *index >= conversation.messages.len() {
                removed.push(*index);
            }
        }
        removed.sort_unstable();
        removed.dedup();

        Ok(IndexPlan { pending, removed })
    }

    /// Writes a planned pass. `embeddings` holds one vector per chunk, in the
    /// order the chunks appear across `plan.pending`.
    pub fn apply(
        &mut self,
        conversation_id: &str,
        updated_at: u64,
        plan: &IndexPlan,
        embeddings: &[Vec<f32>],
    ) -> rusqlite::Result<()> {
        let transaction = self.conn.transaction()?;

        for index in &plan.removed {
            delete_message_chunks(&transaction, conversation_id, *index)?;
            transaction.execute(
                "DELETE FROM message_index WHERE conversation_id = ?1 AND message_index = ?2",
                params![conversation_id, *index as i64],
            )?;
        }

        let mut cursor = 0usize;
        for message in &plan.pending {
            delete_message_chunks(&transaction, conversation_id, message.index)?;
            for (chunk_index, chunk) in message.chunks.iter().enumerate() {
                let embedding = embeddings
                    .get(cursor)
                    .ok_or(rusqlite::Error::InvalidQuery)?;
                cursor += 1;
                transaction.execute(
                    "INSERT INTO chunks(conversation_id, message_index, role, chunk_index, text)
                     VALUES(?1, ?2, ?3, ?4, ?5)",
                    params![
                        conversation_id,
                        message.index as i64,
                        message.role,
                        chunk_index as i64,
                        chunk
                    ],
                )?;
                let id = transaction.last_insert_rowid();
                transaction.execute(
                    "INSERT INTO chunk_vectors(chunk_id, embedding) VALUES(?1, ?2)",
                    params![id, vec_to_blob(embedding)],
                )?;
                transaction.execute(
                    "INSERT INTO chunks_fts(rowid, text) VALUES(?1, ?2)",
                    params![id, chunk],
                )?;
            }
            transaction.execute(
                "INSERT INTO message_index(conversation_id, message_index, content_hash)
                 VALUES(?1, ?2, ?3)
                 ON CONFLICT(conversation_id, message_index)
                 DO UPDATE SET content_hash = excluded.content_hash",
                params![conversation_id, message.index as i64, message.hash],
            )?;
        }

        transaction.execute(
            "INSERT INTO conversations_indexed(conversation_id, updated_at) VALUES(?1, ?2)
             ON CONFLICT(conversation_id) DO UPDATE SET updated_at = excluded.updated_at",
            params![conversation_id, updated_at as i64],
        )?;
        transaction.commit()
    }

    /// Drops every trace of a conversation, used when it is deleted.
    pub fn remove_conversation(&mut self, conversation_id: &str) -> rusqlite::Result<()> {
        let transaction = self.conn.transaction()?;
        let ids: Vec<i64> = {
            let mut statement =
                transaction.prepare("SELECT id FROM chunks WHERE conversation_id = ?1")?;
            let rows = statement.query_map([conversation_id], |row| row.get(0))?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        for id in ids {
            transaction.execute("DELETE FROM chunk_vectors WHERE chunk_id = ?1", [id])?;
            transaction.execute("DELETE FROM chunks_fts WHERE rowid = ?1", [id])?;
        }
        transaction.execute(
            "DELETE FROM chunks WHERE conversation_id = ?1",
            [conversation_id],
        )?;
        transaction.execute(
            "DELETE FROM message_index WHERE conversation_id = ?1",
            [conversation_id],
        )?;
        transaction.execute(
            "DELETE FROM conversations_indexed WHERE conversation_id = ?1",
            [conversation_id],
        )?;
        transaction.commit()
    }

    /// Empties the whole index, used by the manual rebuild.
    pub fn clear(&mut self) -> rusqlite::Result<()> {
        self.conn.execute_batch(
            "DELETE FROM chunk_vectors;
             DELETE FROM chunks;
             DELETE FROM chunks_fts;
             DELETE FROM message_index;
             DELETE FROM conversations_indexed;",
        )
    }

    /// Hybrid search: nearest neighbours by vector plus keyword matches, fused
    /// with reciprocal rank fusion. Every hit also carries the cosine
    /// similarity of its chunk to the query, as a 0–100 score.
    pub fn search(
        &self,
        query_text: &str,
        query_embedding: &[f32],
        limit: usize,
    ) -> rusqlite::Result<Vec<Hit>> {
        let candidates = CANDIDATES.max(limit);
        let vector = self.search_vectors(query_embedding, candidates)?;
        let keyword = self
            .search_keywords(query_text, candidates)
            .unwrap_or_default();

        // Cosine similarity is read from the stored vector for every candidate,
        // including ones found only by keyword, so the score means the same
        // thing for all of them.
        let mut similarity: HashMap<i64, f32> = HashMap::new();
        for hit in vector.iter().chain(keyword.iter()) {
            similarity
                .entry(hit.id)
                .or_insert_with(|| self.cosine_to(hit.id, query_embedding).unwrap_or(0.0));
        }
        Ok(fuse(vector, keyword, &similarity, limit, query_text))
    }

    /// Cosine similarity between the query and one stored chunk vector.
    fn cosine_to(&self, chunk_id: i64, query_embedding: &[f32]) -> rusqlite::Result<f32> {
        let blob: Vec<u8> = self.conn.query_row(
            "SELECT embedding FROM chunk_vectors WHERE chunk_id = ?1",
            [chunk_id],
            |row| row.get(0),
        )?;
        Ok(cosine_similarity(query_embedding, &blob_to_vec(&blob)))
    }

    fn search_vectors(
        &self,
        query_embedding: &[f32],
        limit: usize,
    ) -> rusqlite::Result<Vec<RawHit>> {
        let mut statement = self.conn.prepare(
            "WITH knn AS (
                 SELECT chunk_id, distance
                 FROM chunk_vectors
                 WHERE embedding MATCH ?1 AND k = ?2
             )
             SELECT c.id, c.conversation_id, c.message_index, c.role, c.text
             FROM knn JOIN chunks c ON c.id = knn.chunk_id
             ORDER BY knn.distance",
        )?;
        let rows = statement.query_map(
            params![vec_to_blob(query_embedding), limit as i64],
            row_to_hit,
        )?;
        rows.collect()
    }

    fn search_keywords(&self, query_text: &str, limit: usize) -> rusqlite::Result<Vec<RawHit>> {
        let Some(fts) = fts_query(query_text) else {
            return Ok(Vec::new());
        };
        let mut statement = self.conn.prepare(
            "SELECT c.id, c.conversation_id, c.message_index, c.role, c.text
             FROM chunks_fts JOIN chunks c ON c.id = chunks_fts.rowid
             WHERE chunks_fts MATCH ?1
             ORDER BY bm25(chunks_fts)
             LIMIT ?2",
        )?;
        let rows = statement.query_map(params![fts, limit as i64], row_to_hit)?;
        rows.collect()
    }
}

fn row_to_hit(row: &rusqlite::Row<'_>) -> rusqlite::Result<RawHit> {
    Ok(RawHit {
        id: row.get(0)?,
        conversation_id: row.get(1)?,
        message_index: row.get::<_, i64>(2)? as usize,
        role: row.get(3)?,
        text: row.get(4)?,
    })
}

fn delete_message_chunks(
    conn: &Connection,
    conversation_id: &str,
    message_index: usize,
) -> rusqlite::Result<()> {
    let ids: Vec<i64> = {
        let mut statement = conn
            .prepare("SELECT id FROM chunks WHERE conversation_id = ?1 AND message_index = ?2")?;
        let rows = statement.query_map(params![conversation_id, message_index as i64], |row| {
            row.get(0)
        })?;
        rows.collect::<rusqlite::Result<_>>()?
    };
    for id in ids {
        conn.execute("DELETE FROM chunk_vectors WHERE chunk_id = ?1", [id])?;
        conn.execute("DELETE FROM chunks_fts WHERE rowid = ?1", [id])?;
    }
    conn.execute(
        "DELETE FROM chunks WHERE conversation_id = ?1 AND message_index = ?2",
        params![conversation_id, message_index as i64],
    )?;
    Ok(())
}

/// Merge the vector and keyword rankings. Each list contributes `1 / (k + rank)`
/// per hit, so a chunk found by both rises above one found by either alone.
/// `similarity` supplies the cosine score shown for every hit.
fn fuse(
    vector: Vec<RawHit>,
    keyword: Vec<RawHit>,
    similarity: &HashMap<i64, f32>,
    limit: usize,
    query: &str,
) -> Vec<Hit> {
    let mut scores: HashMap<i64, (f32, RawHit)> = HashMap::new();
    for (rank, hit) in vector.into_iter().enumerate() {
        let entry = scores.entry(hit.id).or_insert((0.0, hit));
        entry.0 += 1.0 / (RRF_K + rank as f32 + 1.0);
    }
    for (rank, hit) in keyword.into_iter().enumerate() {
        let entry = scores.entry(hit.id).or_insert((0.0, hit));
        entry.0 += 1.0 / (RRF_K + rank as f32 + 1.0);
    }

    let mut hits: Vec<(f32, RawHit)> = scores.into_values().collect();
    hits.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
    hits.into_iter()
        .take(limit)
        .map(|(_rank, raw)| Hit {
            score: relevance_percent(similarity.get(&raw.id).copied().unwrap_or(0.0)),
            conversation_id: raw.conversation_id,
            message_index: raw.message_index,
            role: raw.role,
            snippet: make_snippet(&raw.text, query),
        })
        .collect()
}

/// Turn a cosine similarity into the 0–100 score shown in the results list.
///
/// `nomic-embed-text` scores even unrelated text around 0.5, so the raw value
/// is shown as-is: a high score means a close match, and the useful signal is
/// the spread within one result set.
fn relevance_percent(similarity: f32) -> f32 {
    (similarity * 100.0).clamp(0.0, 100.0)
}

/// Cosine similarity of two vectors; zero when either has no length.
fn cosine_similarity(a: &[f32], b: &[f32]) -> f32 {
    let mut dot = 0.0f32;
    let mut norm_a = 0.0f32;
    let mut norm_b = 0.0f32;
    for (x, y) in a.iter().zip(b) {
        dot += x * y;
        norm_a += x * x;
        norm_b += y * y;
    }
    if norm_a == 0.0 || norm_b == 0.0 {
        return 0.0;
    }
    dot / (norm_a.sqrt() * norm_b.sqrt())
}

/// Inverse of `vec_to_blob`.
fn blob_to_vec(blob: &[u8]) -> Vec<f32> {
    blob.as_chunks::<4>()
        .0
        .iter()
        .map(|bytes| f32::from_le_bytes(*bytes))
        .collect()
}

/// The text of one message that is worth embedding. The inlined bodies of text
/// attachments are already part of `content`; an image-only message has none,
/// so its attachment names stand in and at least stay findable.
fn indexable_text(message: &StoredMessage) -> String {
    let text = message.content.trim();
    if !text.is_empty() {
        return text.to_string();
    }
    let mut parts: Vec<&str> = Vec::new();
    parts.extend(message.files.iter().map(String::as_str));
    parts.extend(message.images.iter().map(String::as_str));
    parts.join(" ")
}

/// Split a message body into retrieval-sized chunks.
pub fn chunk_text(text: &str) -> Vec<String> {
    let text = text.trim();
    if text.is_empty() {
        return Vec::new();
    }
    let config = ChunkConfig::new(MIN_CHUNK_CHARS..MAX_CHUNK_CHARS)
        .with_overlap(CHUNK_OVERLAP_CHARS)
        .unwrap_or_else(|_| ChunkConfig::new(MAX_CHUNK_CHARS));
    let splitter = TextSplitter::new(config);
    splitter
        .chunks(text)
        .map(|chunk| chunk.trim().to_string())
        .filter(|chunk| !chunk.is_empty())
        .collect()
}

/// FNV-1a, stable across runs so unchanged messages are not re-embedded.
fn content_hash(text: &str) -> i64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in text.as_bytes() {
        hash ^= *byte as u64;
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash as i64
}

/// sqlite-vec stores vectors as little-endian `f32` blobs.
fn vec_to_blob(vector: &[f32]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(vector.len() * 4);
    for value in vector {
        bytes.extend_from_slice(&value.to_le_bytes());
    }
    bytes
}

/// A safe FTS5 query: every term quoted so punctuation cannot break the
/// parser, joined with OR so partial matches still rank.
fn fts_query(text: &str) -> Option<String> {
    let terms: Vec<String> = text
        .split(|character: char| !character.is_alphanumeric() && character != '_')
        .filter(|term| term.chars().count() >= 2)
        .take(16)
        .map(|term| format!("\"{}\"", term.replace('"', "")))
        .collect();
    if terms.is_empty() {
        None
    } else {
        Some(terms.join(" OR "))
    }
}

/// A one-line excerpt for the results list, centred on the first query term
/// when one can be found.
fn make_snippet(text: &str, query: &str) -> String {
    let collapsed = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let total = collapsed.chars().count();
    if total <= SNIPPET_CHARS {
        return collapsed;
    }
    let start = first_term_char(text, query)
        .map(|position| position.saturating_sub(SNIPPET_CHARS / 3))
        .unwrap_or(0);
    let excerpt: String = collapsed.chars().skip(start).take(SNIPPET_CHARS).collect();
    let lead = if start > 0 { "…" } else { "" };
    let tail = if start + SNIPPET_CHARS < total {
        "…"
    } else {
        ""
    };
    format!("{lead}{excerpt}{tail}")
}

/// Character position of the first query term in `text`, if any.
fn first_term_char(text: &str, query: &str) -> Option<usize> {
    let lower = text.to_lowercase();
    query
        .split_whitespace()
        .filter(|term| term.chars().count() >= 2)
        .filter_map(|term| lower.find(&term.to_lowercase()))
        .min()
        .map(|byte| text[..floor_char_boundary(text, byte)].chars().count())
}

fn floor_char_boundary(text: &str, mut index: usize) -> usize {
    if index >= text.len() {
        return text.len();
    }
    while index > 0 && !text.is_char_boundary(index) {
        index -= 1;
    }
    index
}

/// Progress and outcomes of background indexing, sent back to the UI.
#[derive(Clone, Debug)]
pub enum IndexEvent {
    Progress { done: usize, total: usize },
    Finished { indexed: usize, failed: usize },
    Failed(String),
}

/// The outcome of one search request.
#[derive(Clone, Debug)]
pub enum SearchReply {
    Hits(Vec<Hit>),
    Error(String),
}

/// Work for the writer worker.
enum IndexCommand {
    Index(Conversation),
    Remove(String),
    Reconcile(Vec<String>),
    Rebuild(Vec<String>),
}

/// Work for the reader worker. Kept on its own connection so a long rebuild
/// never makes a search wait.
enum SearchCommand {
    Search {
        query: String,
        limit: usize,
        reply: async_channel::Sender<SearchReply>,
    },
    Count {
        reply: async_channel::Sender<u64>,
    },
}

/// Cloneable handle the UI uses to talk to the indexer workers.
#[derive(Clone)]
pub struct Indexer {
    index_tx: async_channel::Sender<IndexCommand>,
    search_tx: async_channel::Sender<SearchCommand>,
    url: Arc<Mutex<String>>,
    enabled: Arc<AtomicBool>,
}

impl Indexer {
    /// Starts the writer and reader threads. `events` receives indexing progress.
    pub fn spawn(
        path: PathBuf,
        conversations_dir: PathBuf,
        ollama_url: String,
        enabled: bool,
        events: async_channel::Sender<IndexEvent>,
    ) -> Self {
        let (index_tx, index_rx) = async_channel::unbounded();
        let (search_tx, search_rx) = async_channel::unbounded();
        let url = Arc::new(Mutex::new(ollama_url));
        let enabled = Arc::new(AtomicBool::new(enabled));
        {
            let url = url.clone();
            let enabled = enabled.clone();
            let path = path.clone();
            std::thread::spawn(move || {
                run_index_worker(path, conversations_dir, url, enabled, index_rx, events)
            });
        }
        {
            let url = url.clone();
            let enabled = enabled.clone();
            std::thread::spawn(move || run_search_worker(path, url, enabled, search_rx));
        }
        Self {
            index_tx,
            search_tx,
            url,
            enabled,
        }
    }

    /// Turns background indexing and semantic search on or off.
    pub fn set_enabled(&self, enabled: bool) {
        self.enabled.store(enabled, Ordering::Relaxed);
    }

    /// Whether search and indexing are currently enabled.
    pub fn is_enabled(&self) -> bool {
        self.enabled.load(Ordering::Relaxed)
    }

    /// Points the workers at a new Ollama address after Preferences change.
    pub fn set_url(&self, ollama_url: String) {
        if let Ok(mut url) = self.url.lock() {
            *url = ollama_url;
        }
    }

    /// Re-embeds one conversation, skipping messages that did not change.
    pub fn index(&self, conversation: Conversation) {
        if !self.is_enabled() {
            return;
        }
        let _ = self
            .index_tx
            .send_blocking(IndexCommand::Index(conversation));
    }

    /// Forgets a deleted conversation.
    pub fn remove(&self, conversation_id: String) {
        let _ = self
            .index_tx
            .send_blocking(IndexCommand::Remove(conversation_id));
    }

    /// Indexes only conversations whose messages changed since last time.
    pub fn reconcile(&self, conversation_ids: Vec<String>) {
        if !self.is_enabled() {
            return;
        }
        let _ = self
            .index_tx
            .send_blocking(IndexCommand::Reconcile(conversation_ids));
    }

    /// Re-embeds everything from scratch.
    pub fn rebuild(&self, conversation_ids: Vec<String>) {
        if !self.is_enabled() {
            return;
        }
        let _ = self
            .index_tx
            .send_blocking(IndexCommand::Rebuild(conversation_ids));
    }

    /// Number of chunks currently indexed.
    pub fn count(&self) -> async_channel::Receiver<u64> {
        let (reply_tx, reply_rx) = async_channel::bounded(1);
        let _ = self
            .search_tx
            .send_blocking(SearchCommand::Count { reply: reply_tx });
        reply_rx
    }

    /// Runs one hybrid search. The reply arrives on the returned channel.
    pub fn search(&self, query: String, limit: usize) -> async_channel::Receiver<SearchReply> {
        let (reply_tx, reply_rx) = async_channel::bounded(1);
        if !self.is_enabled() {
            let _ = reply_tx.send_blocking(SearchReply::Error(
                "Search is disabled in Preferences.".to_string(),
            ));
            return reply_rx;
        }
        let _ = self.search_tx.send_blocking(SearchCommand::Search {
            query,
            limit,
            reply: reply_tx,
        });
        reply_rx
    }
}

/// Owns the writing connection. It embeds and stores conversations.
fn run_index_worker(
    path: PathBuf,
    conversations_dir: PathBuf,
    url: Arc<Mutex<String>>,
    enabled: Arc<AtomicBool>,
    rx: async_channel::Receiver<IndexCommand>,
    events: async_channel::Sender<IndexEvent>,
) {
    let mut index = match SearchIndex::open(&path) {
        Ok(index) => index,
        Err(error) => {
            let _ = events.send_blocking(IndexEvent::Failed(format!("search index: {error}")));
            return;
        }
    };
    let runtime = match tokio::runtime::Runtime::new() {
        Ok(runtime) => runtime,
        Err(error) => {
            let _ = events.send_blocking(IndexEvent::Failed(format!("tokio runtime: {error}")));
            return;
        }
    };
    let client = reqwest::Client::new();

    while let Ok(command) = rx.recv_blocking() {
        match command {
            IndexCommand::Index(conversation) => {
                if !enabled.load(Ordering::Relaxed) {
                    continue;
                }
                if let Err(error) = index_one(&mut index, &runtime, &client, &url, &conversation) {
                    eprintln!("search: could not index {}: {error}", conversation.id);
                    let _ = events.send_blocking(IndexEvent::Failed(error));
                }
            }
            IndexCommand::Remove(conversation_id) => {
                if let Err(error) = index.remove_conversation(&conversation_id) {
                    eprintln!("search: could not remove {conversation_id}: {error}");
                }
            }
            IndexCommand::Reconcile(conversation_ids) => {
                if !enabled.load(Ordering::Relaxed) {
                    continue;
                }
                batch(
                    &mut index,
                    &runtime,
                    &client,
                    &url,
                    &conversations_dir,
                    conversation_ids,
                    &enabled,
                    &events,
                );
            }
            IndexCommand::Rebuild(conversation_ids) => {
                if !enabled.load(Ordering::Relaxed) {
                    continue;
                }
                if let Err(error) = index.clear() {
                    eprintln!("search: could not clear index: {error}");
                }
                batch(
                    &mut index,
                    &runtime,
                    &client,
                    &url,
                    &conversations_dir,
                    conversation_ids,
                    &enabled,
                    &events,
                );
            }
        }
    }
}

/// Owns a second, read-only connection so searches stay responsive while the
/// writer is busy. WAL lets the two run at the same time.
fn run_search_worker(
    path: PathBuf,
    url: Arc<Mutex<String>>,
    enabled: Arc<AtomicBool>,
    rx: async_channel::Receiver<SearchCommand>,
) {
    let index = match SearchIndex::open_reader(&path) {
        Ok(index) => index,
        Err(error) => {
            eprintln!("search: reader could not open the index: {error}");
            return;
        }
    };
    let runtime = match tokio::runtime::Runtime::new() {
        Ok(runtime) => runtime,
        Err(error) => {
            eprintln!("search: reader tokio runtime: {error}");
            return;
        }
    };
    let client = reqwest::Client::new();

    while let Ok(command) = rx.recv_blocking() {
        match command {
            SearchCommand::Search {
                query,
                limit,
                reply,
            } => {
                let result = if enabled.load(Ordering::Relaxed) {
                    run_search(&index, &runtime, &client, &url, &query, limit)
                } else {
                    SearchReply::Error("Search is disabled in Preferences.".to_string())
                };
                let _ = reply.send_blocking(result);
            }
            SearchCommand::Count { reply } => {
                let _ = reply.send_blocking(index.chunk_count().unwrap_or(0));
            }
        }
    }
}

/// Index a list of conversations, reading each one from disk as it is reached
/// so the whole corpus is never held in memory at once.
#[allow(clippy::too_many_arguments)]
fn batch(
    index: &mut SearchIndex,
    runtime: &tokio::runtime::Runtime,
    client: &reqwest::Client,
    url: &Arc<Mutex<String>>,
    conversations_dir: &Path,
    conversation_ids: Vec<String>,
    enabled: &AtomicBool,
    events: &async_channel::Sender<IndexEvent>,
) {
    let total = conversation_ids.len();
    let mut indexed = 0usize;
    let mut failed = 0usize;
    for (position, id) in conversation_ids.iter().enumerate() {
        if !enabled.load(Ordering::Relaxed) {
            break;
        }
        if let Some(conversation) = crate::store::load_one_in(conversations_dir, id) {
            // Fast path: nothing changed since the last pass, so there is no
            // need to even plan the conversation.
            let fresh = matches!(
                index.indexed_at(&conversation.id),
                Ok(Some(at)) if at == conversation.updated_at
            );
            if !fresh {
                match index_one(index, runtime, client, url, &conversation) {
                    Ok(()) => indexed += 1,
                    Err(error) => {
                        failed += 1;
                        eprintln!("search: could not index {}: {error}", conversation.id);
                        let _ = events.send_blocking(IndexEvent::Failed(error));
                    }
                }
            }
        }
        let _ = events.send_blocking(IndexEvent::Progress {
            done: position + 1,
            total,
        });
    }
    let _ = events.send_blocking(IndexEvent::Finished { indexed, failed });
}

/// Index one conversation, embedding only the chunks that changed.
fn index_one(
    index: &mut SearchIndex,
    runtime: &tokio::runtime::Runtime,
    client: &reqwest::Client,
    url: &Arc<Mutex<String>>,
    conversation: &Conversation,
) -> Result<(), String> {
    let plan = index
        .plan(conversation)
        .map_err(|error| format!("plan: {error}"))?;
    if plan.is_empty() {
        index
            .mark_indexed(&conversation.id, conversation.updated_at)
            .map_err(|error| format!("mark: {error}"))?;
        return Ok(());
    }

    let mut inputs = Vec::with_capacity(plan.chunk_count());
    for message in &plan.pending {
        for chunk in &message.chunks {
            inputs.push(format!("{DOC_PREFIX}{chunk}"));
        }
    }
    let embeddings = if inputs.is_empty() {
        Vec::new()
    } else {
        let endpoint = current_url(url);
        runtime.block_on(embed_all(client, &endpoint, &inputs))?
    };
    index
        .apply(
            &conversation.id,
            conversation.updated_at,
            &plan,
            &embeddings,
        )
        .map_err(|error| format!("apply: {error}"))
}

fn run_search(
    index: &SearchIndex,
    runtime: &tokio::runtime::Runtime,
    client: &reqwest::Client,
    url: &Arc<Mutex<String>>,
    query: &str,
    limit: usize,
) -> SearchReply {
    let text = query.trim();
    if text.is_empty() {
        return SearchReply::Hits(Vec::new());
    }
    let endpoint = current_url(url);
    let input = format!("{QUERY_PREFIX}{text}");
    let mut embeddings = match runtime.block_on(embed_all(client, &endpoint, &[input])) {
        Ok(embeddings) => embeddings,
        Err(error) => return SearchReply::Error(error),
    };
    if embeddings.is_empty() {
        return SearchReply::Error("Ollama returned no embedding".to_string());
    }
    match index.search(text, &embeddings.remove(0), limit) {
        Ok(hits) => SearchReply::Hits(hits),
        Err(error) => SearchReply::Error(format!("query: {error}")),
    }
}

fn current_url(url: &Arc<Mutex<String>>) -> String {
    url.lock().map(|url| url.clone()).unwrap_or_default()
}

/// Embed every input, in batches, against Ollama's `/api/embed`.
async fn embed_all(
    client: &reqwest::Client,
    ollama_url: &str,
    inputs: &[String],
) -> Result<Vec<Vec<f32>>, String> {
    let mut vectors = Vec::with_capacity(inputs.len());
    for batch in inputs.chunks(EMBED_BATCH) {
        vectors.extend(embed(client, ollama_url, batch).await?);
    }
    Ok(vectors)
}

async fn embed(
    client: &reqwest::Client,
    ollama_url: &str,
    inputs: &[String],
) -> Result<Vec<Vec<f32>>, String> {
    #[derive(serde::Serialize)]
    struct Request<'a> {
        model: &'a str,
        input: &'a [String],
    }
    #[derive(serde::Deserialize)]
    struct Response {
        embeddings: Option<Vec<Vec<f32>>>,
    }

    let endpoint = format!("{}/api/embed", ollama_url.trim_end_matches('/'));
    let response = client
        .post(&endpoint)
        .json(&Request {
            model: EMBED_MODEL,
            input: inputs,
        })
        .send()
        .await
        .map_err(|error| format!("request error: {error}"))?;
    if !response.status().is_success() {
        return Err(format!(
            "HTTP {} — is `{EMBED_MODEL}` installed? Try `ollama pull {EMBED_MODEL}`",
            response.status()
        ));
    }
    let body: Response = response
        .json()
        .await
        .map_err(|error| format!("parse error: {error}"))?;
    body.embeddings
        .ok_or_else(|| "Ollama returned no embeddings".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_path(name: &str) -> PathBuf {
        let unique = format!(
            "maimakterion-search-{}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|duration| duration.as_nanos())
                .unwrap_or(0),
            name
        );
        std::env::temp_dir().join(unique).join("search.db")
    }

    fn conversation(messages: &[(&str, &str)]) -> Conversation {
        let mut conversation = Conversation::new(Some("model".to_string()));
        conversation.id = "conv".to_string();
        conversation.updated_at = 1;
        for (role, content) in messages {
            conversation.push(role, (*content).to_string());
        }
        conversation
    }

    fn vector(seed: f32) -> Vec<f32> {
        // A deterministic unit-ish vector that varies with `seed`.
        let mut vector = vec![0.0f32; EMBED_DIM];
        for (index, value) in vector.iter_mut().enumerate() {
            *value = ((index as f32 + seed) * 0.001).sin();
        }
        let norm = vector.iter().map(|value| value * value).sum::<f32>().sqrt();
        for value in &mut vector {
            *value /= norm;
        }
        vector
    }

    #[test]
    fn chunks_long_text_within_bounds() {
        let text = "sentence. ".repeat(1000);
        let chunks = chunk_text(&text);
        assert!(chunks.len() > 1);
        for chunk in &chunks {
            assert!(chunk.chars().count() <= MAX_CHUNK_CHARS + CHUNK_OVERLAP_CHARS);
        }
    }

    #[test]
    fn chunking_skips_blank_text() {
        assert!(chunk_text("   \n  ").is_empty());
    }

    #[test]
    fn hash_is_stable_and_sensitive() {
        assert_eq!(content_hash("hello"), content_hash("hello"));
        assert_ne!(content_hash("hello"), content_hash("hello!"));
    }

    #[test]
    fn blob_is_little_endian() {
        let blob = vec_to_blob(&[1.0f32, -2.0f32]);
        assert_eq!(blob.len(), 8);
        assert_eq!(&blob[0..4], &1.0f32.to_le_bytes());
        assert_eq!(&blob[4..8], &(-2.0f32).to_le_bytes());
    }

    #[test]
    fn fts_query_quotes_and_joins_terms() {
        assert_eq!(
            fts_query("hello world").as_deref(),
            Some("\"hello\" OR \"world\"")
        );
        // Punctuation cannot break the parser and single letters are dropped.
        assert_eq!(
            fts_query("a; DROP TABLE").as_deref(),
            Some("\"DROP\" OR \"TABLE\"")
        );
        assert_eq!(fts_query("!!!"), None);
    }

    #[test]
    fn snippet_is_bounded() {
        let long = "word ".repeat(500);
        let snippet = make_snippet(&long, "word");
        assert!(snippet.chars().count() <= SNIPPET_CHARS + 2);
        assert_eq!(make_snippet("short", "x"), "short");
    }

    #[test]
    fn plan_only_embeds_changed_messages() {
        let mut index = SearchIndex::open_in_memory().unwrap();
        let conversation =
            conversation(&[("user", "first question"), ("assistant", "first answer")]);
        let plan = index.plan(&conversation).unwrap();
        assert_eq!(plan.pending.len(), 2);

        // Store the plan so the next pass sees the messages as unchanged.
        let embeddings = vec![vector(1.0), vector(2.0)];
        index
            .apply(
                &conversation.id,
                conversation.updated_at,
                &plan,
                &embeddings,
            )
            .unwrap();

        let again = index.plan(&conversation).unwrap();
        assert!(again.is_empty());

        // Appending a message only queues the new one.
        let mut grown = conversation.clone();
        grown.push("user", "second question".to_string());
        let plan = index.plan(&grown).unwrap();
        assert_eq!(plan.pending.len(), 1);
        assert_eq!(plan.pending[0].index, 2);

        // Truncating removes the chunks of the dropped message.
        let mut truncated = conversation.clone();
        truncated.messages.truncate(1);
        let plan = index.plan(&truncated).unwrap();
        assert_eq!(plan.removed, vec![1]);
    }

    #[test]
    fn vector_search_returns_the_nearest_chunk() {
        let mut index = SearchIndex::open_in_memory().unwrap();
        let conversation = conversation(&[("user", "the cat sat"), ("assistant", "the dog ran")]);
        let plan = index.plan(&conversation).unwrap();
        let embeddings = vec![vector(0.0), vector(10.0)];
        index
            .apply(
                &conversation.id,
                conversation.updated_at,
                &plan,
                &embeddings,
            )
            .unwrap();

        let hits = index.search_vectors(&vector(0.01), 2).unwrap();
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].message_index, 0);
        assert_eq!(hits[0].text, "the cat sat");
    }

    #[test]
    fn keyword_search_matches_exact_words() {
        let mut index = SearchIndex::open_in_memory().unwrap();
        let conversation = conversation(&[
            ("user", "how do I configure sqlite_vec?"),
            ("assistant", "unrelated text"),
        ]);
        let plan = index.plan(&conversation).unwrap();
        let embeddings = vec![vector(0.0), vector(1.0)];
        index
            .apply(
                &conversation.id,
                conversation.updated_at,
                &plan,
                &embeddings,
            )
            .unwrap();

        let hits = index.search_keywords("sqlite_vec", 5).unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].message_index, 0);
    }

    #[test]
    fn blob_round_trips_and_cosine_is_correct() {
        let original = vec![0.1f32, -0.5, 2.0, 0.0];
        assert_eq!(blob_to_vec(&vec_to_blob(&original)), original);
        assert!((cosine_similarity(&[1.0, 0.0], &[1.0, 0.0]) - 1.0).abs() < 1e-6);
        assert!(cosine_similarity(&[1.0, 0.0], &[0.0, 1.0]).abs() < 1e-6);
        assert_eq!(cosine_similarity(&[0.0, 0.0], &[1.0, 0.0]), 0.0);
    }

    #[test]
    fn search_reports_a_similarity_score() {
        let mut index = SearchIndex::open_in_memory().unwrap();
        let conversation = conversation(&[("user", "alpha topic"), ("assistant", "beta topic")]);
        let plan = index.plan(&conversation).unwrap();
        index
            .apply(
                &conversation.id,
                conversation.updated_at,
                &plan,
                &[vector(0.0), vector(5.0)],
            )
            .unwrap();

        // The query is identical to the first chunk's stored vector, so its
        // cosine similarity — and therefore its score — is 100.
        let hits = index.search("alpha", &vector(0.0), 5).unwrap();
        assert_eq!(hits[0].message_index, 0);
        assert!(
            (hits[0].score - 100.0).abs() < 0.5,
            "score was {}",
            hits[0].score
        );
        assert!(hits.iter().all(|hit| (0.0..=100.0).contains(&hit.score)));
    }

    #[test]
    fn removing_a_conversation_clears_every_table() {
        let mut index = SearchIndex::open_in_memory().unwrap();
        let conversation = conversation(&[("user", "hello there")]);
        let plan = index.plan(&conversation).unwrap();
        index
            .apply(
                &conversation.id,
                conversation.updated_at,
                &plan,
                &[vector(1.0)],
            )
            .unwrap();
        assert_eq!(index.chunk_count().unwrap(), 1);

        index.remove_conversation(&conversation.id).unwrap();
        assert_eq!(index.chunk_count().unwrap(), 0);
        assert!(index.indexed_at(&conversation.id).unwrap().is_none());
        assert!(index.search_keywords("hello", 5).unwrap().is_empty());
    }

    #[test]
    fn reader_connection_sees_written_data() {
        let path = temp_path("reader");
        {
            let mut index = SearchIndex::open(&path).unwrap();
            let conversation = conversation(&[("user", "shared data")]);
            let plan = index.plan(&conversation).unwrap();
            index
                .apply(
                    &conversation.id,
                    conversation.updated_at,
                    &plan,
                    &[vector(1.0)],
                )
                .unwrap();
        }
        let reader = SearchIndex::open_reader(&path).unwrap();
        assert_eq!(reader.chunk_count().unwrap(), 1);
        assert!(!reader.search_keywords("shared", 5).unwrap().is_empty());
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn reopening_the_same_file_keeps_the_index() {
        let path = temp_path("reopen");
        {
            let mut index = SearchIndex::open(&path).unwrap();
            let conversation = conversation(&[("user", "persist me")]);
            let plan = index.plan(&conversation).unwrap();
            index
                .apply(
                    &conversation.id,
                    conversation.updated_at,
                    &plan,
                    &[vector(1.0)],
                )
                .unwrap();
        }
        let index = SearchIndex::open(&path).unwrap();
        assert_eq!(index.chunk_count().unwrap(), 1);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }
}
