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
pub(crate) struct RawHit {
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


mod conversations;
mod index;
mod index_plan;
mod index_query;
mod text;
mod text_query;
mod worker;
mod worker_index;
mod worker_search;
#[cfg(test)]
mod tests;

pub use conversations::*;
pub(crate) use text::*;
pub(crate) use text_query::*;
pub(crate) use worker::*;
pub(crate) use worker_index::*;
pub(crate) use worker_search::*;
