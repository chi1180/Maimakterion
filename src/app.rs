//! Shared application state and UI event definitions.

use crate::metrics::ResponseMetrics;
use crate::renderer;
use crate::settings;
use crate::store;
use std::sync::{Arc, Mutex};

#[derive(Clone, Debug)]
pub(crate) enum UiEvent {
    ModelsLoaded(Vec<String>),
    ModelsError(String),
    CapabilitiesLoaded {
        model: String,
        supports_thinking: bool,
        supports_vision: bool,
    },
    ChatToken {
        request_id: u64,
        token: String,
    },
    ThinkingToken {
        request_id: u64,
        token: String,
    },
    ChatDone {
        request_id: u64,
        metrics: ResponseMetrics,
    },
    ChatError {
        request_id: u64,
        message: String,
    },
    // User pressed stop: same cleanup as ChatError (keep the partial
    // answer) but not an error, so no error bubble is shown.
    ChatStopped {
        request_id: u64,
    },
    Renderer(renderer::RendererEvent),
}

/// The latest exchange held aside while its user prompt is being edited.
/// The stored conversation is left untouched until the edit is sent or
/// cancelled, so cancelling can restore it without rewriting the file.
#[derive(Clone, Debug)]
pub(crate) struct EditStash {
    pub(crate) conversation_id: String,
    pub(crate) start_index: usize,
    /// Latest user message and the answer (or stopped partial answer) after it.
    pub(crate) messages: Vec<store::StoredMessage>,
    /// Whether `messages` ends with a partial answer captured mid-stream.
    /// That answer only lived in `AppState`, so cancelling must also persist it.
    pub(crate) partial_assistant: bool,
}

#[derive(Clone)]
pub(crate) struct AppState {
    pub(crate) ollama_url: String,
    pub(crate) num_ctx: u32,
    pub(crate) messages: Vec<store::StoredMessage>,
    pub(crate) is_generating: bool,
    pub(crate) cancel_flag: Arc<Mutex<bool>>,
    pub(crate) current_assistant: String,
    /// Thinking text accumulated for the active request, kept so switching
    /// back to the generating conversation can resume the live block.
    pub(crate) current_thinking: String,
    /// Conversation the active request belongs to. Generation continues if
    /// the reader opens another conversation.
    pub(crate) generating_id: Option<String>,
    /// Identifies the current request so late events from a stopped or
    /// superseded generation cannot touch the conversation.
    pub(crate) active_request: u64,
    pub(crate) edit_stash: Option<EditStash>,
    pub(crate) think: bool,
    pub(crate) supports_thinking: bool,
    pub(crate) supports_vision: bool,
}

impl AppState {
    pub(crate) fn new(settings: &settings::Settings) -> Self {
        Self {
            ollama_url: settings.ollama_url.clone(),
            num_ctx: settings.num_ctx,
            messages: Vec::new(),
            is_generating: false,
            cancel_flag: Arc::new(Mutex::new(false)),
            current_assistant: String::new(),
            current_thinking: String::new(),
            generating_id: None,
            active_request: 0,
            edit_stash: None,
            think: true,
            supports_thinking: false,
            supports_vision: false,
        }
    }
}
