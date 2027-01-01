use super::*;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum SearchMode {
    Messages,
    Conversations,
}

#[derive(Clone)]
pub(crate) enum SearchTarget {
    Message {
        conversation_id: String,
        message_index: usize,
    },
    Conversation {
        conversation_id: String,
    },
}

/// State and async search flow shared by the dialog's entry and mode switch.
#[derive(Clone)]
pub(crate) struct SearchSession {
    view: ChatView,
    indexer: search::Indexer,
    entry: gtk4::SearchEntry,
    results: gtk4::ListBox,
    status: gtk4::Label,
    spinner: gtk4::Spinner,
    targets: Rc<RefCell<Vec<SearchTarget>>>,
    mode: Rc<Cell<SearchMode>>,
    generation: Rc<Cell<u64>>,
}

impl SearchSession {
    pub(crate) fn new(
        view: ChatView,
        indexer: search::Indexer,
        entry: gtk4::SearchEntry,
        results: gtk4::ListBox,
        status: gtk4::Label,
        spinner: gtk4::Spinner,
    ) -> Self {
        Self {
            view,
            indexer,
            entry,
            results,
            status,
            spinner,
            targets: Rc::new(RefCell::new(Vec::new())),
            mode: Rc::new(Cell::new(SearchMode::Messages)),
            generation: Rc::new(Cell::new(0u64)),
        }
    }

    /// Debounce typing so a search runs only after the user pauses. Stale
    /// timers just see a newer generation and do nothing.
    pub(crate) fn schedule(&self, query: String) {
        self.reset();
        let current = self.generation.get().wrapping_add(1);
        self.generation.set(current);
        if query.trim().is_empty() {
            self.status.set_text("");
            self.spinner.set_visible(false);
            self.spinner.stop();
            return;
        }
        let session = self.clone();
        gtk4::glib::timeout_add_local_once(std::time::Duration::from_millis(250), move || {
            if session.generation.get() != current {
                return;
            }
            session.launch(query, current);
        });
    }

    pub(crate) fn set_mode(&self, mode: SearchMode) {
        if self.mode.get() == mode {
            return;
        }
        self.mode.set(mode);
        self.entry.set_placeholder_text(Some(match mode {
            SearchMode::Messages => "Search messages",
            SearchMode::Conversations => "Search conversations",
        }));
        let query = self.entry.text().trim().to_string();
        self.reset();
        let current = self.generation.get().wrapping_add(1);
        self.generation.set(current);
        if query.is_empty() {
            self.status.set_text("");
            self.spinner.set_visible(false);
            self.spinner.stop();
            return;
        }
        self.launch(query, current);
    }

    pub(crate) fn activate(&self, row: &gtk4::ListBoxRow, dialog: &adw::Dialog) {
        let target = self
            .targets
            .borrow()
            .get(row.index().max(0) as usize)
            .cloned();
        let Some(target) = target else {
            return;
        };
        match target {
            SearchTarget::Message {
                conversation_id,
                message_index,
            } => self.view.open(&conversation_id, Some(message_index)),
            SearchTarget::Conversation { conversation_id } => {
                self.view.open(&conversation_id, None)
            }
        }
        dialog.close();
    }

    fn reset(&self) {
        clear_results(&self.results);
        self.targets.borrow_mut().clear();
    }

    fn launch(&self, query: String, current: u64) {
        self.spinner.set_visible(true);
        self.spinner.start();
        self.status.set_text("Searching…");
        let limit = match self.mode.get() {
            SearchMode::Messages => 30,
            SearchMode::Conversations => search::CONVERSATION_SEARCH_LIMIT,
        };
        let receiver = self.indexer.search(query, limit);
        let session = self.clone();
        gtk4::glib::spawn_future_local(async move {
            let reply = receiver.recv().await;
            // A newer query or mode switch superseded this request.
            if session.generation.get() != current {
                return;
            }
            session.finish(reply);
        });
    }

    fn finish(&self, reply: Result<search::SearchReply, async_channel::RecvError>) {
        self.spinner.stop();
        self.spinner.set_visible(false);
        match reply {
            Ok(search::SearchReply::Hits(found)) => {
                let mode = self.mode.get();
                let count = match mode {
                    SearchMode::Messages => self.fill_messages(found),
                    SearchMode::Conversations => self.fill_conversations(found),
                };
                if count == 0 {
                    self.status.set_text("No matches");
                    return;
                }
                let text = match mode {
                    SearchMode::Messages => {
                        format!("{count} result{}", if count == 1 { "" } else { "s" })
                    }
                    SearchMode::Conversations => {
                        format!("{count} conversation{}", if count == 1 { "" } else { "s" })
                    }
                };
                self.status.set_text(&text);
                if let Some(row) = self.results.row_at_index(0) {
                    self.results.select_row(Some(&row));
                }
            }
            Ok(search::SearchReply::Error(error)) => self.status.set_text(&error),
            Err(_) => self.status.set_text("Search failed"),
        }
    }

    fn fill_messages(&self, found: Vec<search::Hit>) -> usize {
        let count = found.len();
        for hit in found {
            let title = conversation_title(&self.view, &hit.conversation_id);
            self.results.append(&build_result_row(&title, &hit));
            self.targets.borrow_mut().push(SearchTarget::Message {
                conversation_id: hit.conversation_id,
                message_index: hit.message_index,
            });
        }
        count
    }

    fn fill_conversations(&self, found: Vec<search::Hit>) -> usize {
        let ranked = search::conversation_hits(&found, 30);
        let count = ranked.len();
        for hit in ranked {
            let title = conversation_title(&self.view, &hit.conversation_id);
            self.results.append(&build_conversation_row(&title, &hit));
            self.targets.borrow_mut().push(SearchTarget::Conversation {
                conversation_id: hit.conversation_id,
            });
        }
        count
    }
}
