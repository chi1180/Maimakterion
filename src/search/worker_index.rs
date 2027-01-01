use super::*;

/// Owns the writing connection. It embeds and stores conversations.
pub(crate) fn run_index_worker(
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
pub(crate) fn run_search_worker(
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
