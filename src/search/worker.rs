use super::*;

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
pub(crate) enum IndexCommand {
    Index(Conversation),
    Remove(String),
    Reconcile(Vec<String>),
    Rebuild(Vec<String>),
}

/// Work for the reader worker. Kept on its own connection so a long rebuild
/// never makes a search wait.
pub(crate) enum SearchCommand {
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

