//! Chat surface state: opening conversations, replaying history and the
//! last-prompt edit flow.

use crate::app::{AppState, EditStash, UiEvent};
use crate::attachments::{
    MAX_ATTACHMENTS, PendingAttachment, attached_file_bodies, attachment_url, pending_from_file,
    refresh_attachment_tray,
};
use crate::metrics::{
    ResponseMetrics, estimate_tokens, metrics_first_token_seconds, metrics_generation_seconds,
    metrics_prompt_speed, metrics_speed, nanos_to_secs,
};
use crate::ollama::spawn_chat;
use crate::renderer;
use crate::search;
use crate::settings;
use crate::store;
use crate::ui::composer::refresh_composer_state;
use crate::ui::details::{ChatDetails, ContextMeter, refresh_chat_details, set_think_chip};
use crate::ui::models::{select_model, selected_model};
use crate::ui::sidebar::{refresh_sidebar, select_sidebar_row};
use gtk4::prelude::*;
use std::sync::{Arc, Mutex};

/// Widgets and shared state needed to enter or leave edit mode for the latest
/// user prompt.
#[derive(Clone)]
pub(crate) struct EditUi {
    pub(crate) state: Arc<Mutex<AppState>>,
    pub(crate) conversations: Arc<Mutex<Vec<store::Conversation>>>,
    pub(crate) current_id: Arc<Mutex<Option<String>>>,
    pub(crate) sidebar: gtk4::ListBox,
    pub(crate) chat: renderer::ChatRenderer,
    pub(crate) text_view: gtk4::TextView,
    pub(crate) pending: Arc<Mutex<Vec<PendingAttachment>>>,
    pub(crate) tray: gtk4::Box,
    pub(crate) scroller: gtk4::ScrolledWindow,
    pub(crate) meter: ContextMeter,
    pub(crate) details: ChatDetails,
    pub(crate) model_dropdown: gtk4::DropDown,
    pub(crate) cancel_btn: gtk4::Button,
    pub(crate) action_btn: gtk4::Button,
    pub(crate) indexer: search::Indexer,
}

/// Everything needed to load a conversation into the chat surface. Cloned
/// into the sidebar and the search dialog so both open conversations the same
/// way, including jumping to a specific message.
#[derive(Clone)]
pub(crate) struct ChatView {
    pub(crate) state: Arc<Mutex<AppState>>,
    pub(crate) conversations: Arc<Mutex<Vec<store::Conversation>>>,
    pub(crate) current_id: Arc<Mutex<Option<String>>>,
    pub(crate) sidebar: gtk4::ListBox,
    pub(crate) chat: renderer::ChatRenderer,
    pub(crate) model_dropdown: gtk4::DropDown,
    pub(crate) think_action: gtk4::gio::SimpleAction,
    pub(crate) think_chip: gtk4::Button,
    pub(crate) meter: ContextMeter,
    pub(crate) pending: Arc<Mutex<Vec<PendingAttachment>>>,
    pub(crate) tray: gtk4::Box,
    pub(crate) scroller: gtk4::ScrolledWindow,
    pub(crate) details: ChatDetails,
    pub(crate) text_view: gtk4::TextView,
    pub(crate) add_menu_btn: gtk4::MenuButton,
    pub(crate) cancel_btn: gtk4::Button,
    pub(crate) action_btn: gtk4::Button,
    pub(crate) hint_label: gtk4::Label,
    pub(crate) edit_ui: EditUi,
}

impl ChatView {
    /// Loads the conversation with `id`, if it still exists, and highlights it
    /// in the sidebar.
    pub(crate) fn open(&self, id: &str, scroll_to: Option<usize>) {
        let conversation = {
            let items = self.conversations.lock().unwrap();
            match items.iter().find(|conversation| conversation.id == id) {
                Some(conversation) => conversation.clone(),
                None => return,
            }
        };
        self.open_conversation(&conversation, scroll_to);
        select_sidebar_row(&self.sidebar, &self.conversations, id);
    }

    /// Replaces the in-memory history with a stored conversation and re-renders
    /// it. An answer still streaming in another conversation keeps running in
    /// the background; switching back reattaches to its partial output.
    pub(crate) fn open_conversation(
        &self,
        conversation: &store::Conversation,
        scroll_to: Option<usize>,
    ) {
        // Leaving edit mode restores the held exchange before switching away.
        cancel_edit(&self.edit_ui);
        if let Some(model_name) = &conversation.model {
            select_model(&self.model_dropdown, model_name);
        }
        let history: Vec<store::StoredMessage> = conversation.messages.clone();
        let (resume, resume_assistant, resume_thinking) = {
            let mut state = self.state.lock().unwrap();
            state.messages = history.clone();
            state.think = conversation.think;
            let resume = state.is_generating
                && state.generating_id.as_deref() == Some(conversation.id.as_str());
            let resume_assistant = if resume {
                state.current_assistant.clone()
            } else {
                String::new()
            };
            let resume_thinking = if resume {
                state.current_thinking.clone()
            } else {
                String::new()
            };
            if !state.is_generating {
                state.current_assistant.clear();
                state.current_thinking.clear();
            }
            (resume, resume_assistant, resume_thinking)
        };
        self.think_action
            .set_state(&gtk4::glib::Variant::from(conversation.think));
        set_think_chip(&self.think_chip, conversation.think);

        self.pending.lock().unwrap().clear();
        refresh_attachment_tray(&self.tray, &self.scroller, &self.pending);
        replay_history(&self.chat, &conversation.id, &history);
        if resume {
            self.chat.begin_assistant(history.len());
            if !resume_assistant.is_empty() {
                self.chat.append_delta(&resume_assistant);
            } else if !resume_thinking.is_empty() {
                self.chat.append_thinking(&resume_thinking);
            }
        }
        let limit = self
            .state
            .lock()
            .map(|state| state.num_ctx)
            .unwrap_or(settings::DEFAULT_NUM_CTX);
        self.meter.reset(limit);
        let cleared_unread = {
            let mut items = self.conversations.lock().unwrap();
            match items.iter_mut().find(|item| item.id == conversation.id) {
                Some(item) if item.unread => {
                    item.unread = false;
                    let _ = store::save(item);
                    true
                }
                _ => false,
            }
        };
        *self.current_id.lock().unwrap() = Some(conversation.id.clone());
        refresh_composer_state(
            &self.state,
            &self.current_id,
            &self.text_view,
            &self.add_menu_btn,
            &self.model_dropdown,
            &self.cancel_btn,
            &self.action_btn,
            &self.hint_label,
        );
        if cleared_unread {
            // Do not rebuild the list from inside the row-selected callback
            // that may have opened this conversation; wait for idle.
            let sidebar = self.sidebar.clone();
            let conversations = self.conversations.clone();
            let current_id = self.current_id.clone();
            gtk4::glib::idle_add_local_once(move || {
                refresh_sidebar(&sidebar, &conversations, &current_id);
            });
        }
        refresh_chat_details(
            &self.details,
            &self.state,
            &self.conversations,
            &self.current_id,
            &self.model_dropdown,
            &self.chat,
        );
        if let Some(index) = scroll_to {
            self.chat.scroll_to_message(index);
        }
    }
}

/// Regenerate the last answer: drop it, replay the remaining history, and ask
/// the model again. Used by the per-message Redo action.
#[allow(clippy::too_many_arguments)]
pub(crate) fn regenerate_last(
    state: &Arc<Mutex<AppState>>,
    tx: &async_channel::Sender<UiEvent>,
    chat: &renderer::ChatRenderer,
    model_dropdown: &gtk4::DropDown,
    action_btn: &gtk4::Button,
    conversations: &Arc<Mutex<Vec<store::Conversation>>>,
    current_id: &Arc<Mutex<Option<String>>>,
    sidebar: &gtk4::ListBox,
    meter: &ContextMeter,
    details: &ChatDetails,
    indexer: &search::Indexer,
) {
    let Some(model_name) = selected_model(model_dropdown) else {
        return;
    };
    let Some(conversation_id) = current_id.lock().unwrap().clone() else {
        return;
    };
    let (history, request_id, cancel_flag, ollama_url, num_ctx, think_option) = {
        let mut s = match state.lock() {
            Ok(state) => state,
            Err(_) => return,
        };
        if s.is_generating || s.edit_stash.is_some() {
            return;
        }
        if s.messages
            .last()
            .map(|message| message.role == "assistant")
            .unwrap_or(false)
        {
            s.messages.pop();
        }
        if s.messages.is_empty() {
            return;
        }
        s.is_generating = true;
        s.generating_id = Some(conversation_id.clone());
        if let Ok(mut cf) = s.cancel_flag.lock() {
            *cf = true;
        }
        s.cancel_flag = Arc::new(Mutex::new(false));
        s.active_request = s.active_request.wrapping_add(1);
        let request_id = s.active_request;
        s.current_assistant.clear();
        s.current_thinking.clear();
        let think_option = if s.supports_thinking && !s.think {
            Some(false)
        } else {
            None
        };
        (
            s.messages.clone(),
            request_id,
            s.cancel_flag.clone(),
            s.ollama_url.clone(),
            s.num_ctx,
            think_option,
        )
    };
    {
        let mut items = conversations.lock().unwrap();
        if let Some(conversation) = items
            .iter_mut()
            .find(|conversation| conversation.id == conversation_id)
        {
            if conversation
                .messages
                .last()
                .map(|message| message.role == "assistant")
                .unwrap_or(false)
            {
                conversation.messages.pop();
                conversation.touch();
                let _ = store::save(conversation);
                indexer.index(conversation.clone());
            }
        }
    }
    refresh_sidebar(sidebar, conversations, current_id);
    replay_history(chat, &conversation_id, &history);
    chat.begin_assistant(history.len());
    let limit = state
        .lock()
        .map(|state| state.num_ctx)
        .unwrap_or(settings::DEFAULT_NUM_CTX);
    meter.reset(limit);
    action_btn.set_icon_name("media-playback-stop-symbolic");
    action_btn.set_tooltip_text(Some("Stop generating"));
    refresh_chat_details(
        details,
        state,
        conversations,
        current_id,
        model_dropdown,
        chat,
    );
    spawn_chat(
        tx.clone(),
        model_name,
        Some(conversation_id),
        request_id,
        ollama_url,
        num_ctx,
        history,
        cancel_flag,
        think_option,
    );
}

/// Load the latest user prompt back into the composer and park the held
/// exchange. Images and inlined text files become pending attachments again.
/// The stored conversation is left untouched until the edit is sent or
/// cancelled.
pub(crate) fn begin_edit(ui: &EditUi, index: usize) -> bool {
    let Some(conversation_id) = ui.current_id.lock().unwrap().clone() else {
        return false;
    };
    let (history, latest_user) = {
        let mut s = match ui.state.lock() {
            Ok(state) => state,
            Err(_) => return false,
        };
        if s.edit_stash.is_some() {
            return false;
        }
        // Editing is only possible for a request belonging to this view; a
        // background answer in another conversation keeps the global request
        // slot occupied.
        if s.is_generating && s.generating_id.as_deref() != Some(conversation_id.as_str()) {
            return false;
        }
        // Only the latest user prompt can be edited, even if a stale renderer
        // action arrives after the history moved on.
        let Some(latest_user_index) = s
            .messages
            .iter()
            .rposition(|message| message.role == "user")
        else {
            return false;
        };
        if index != latest_user_index {
            return false;
        }

        let was_generating = s.is_generating;
        let partial = if was_generating {
            if let Ok(mut cf) = s.cancel_flag.lock() {
                *cf = true;
            }
            // Ignore any late tokens or ChatStopped from the cancelled request.
            s.active_request = s.active_request.wrapping_add(1);
            s.is_generating = false;
            s.generating_id = None;
            s.current_thinking.clear();
            std::mem::take(&mut s.current_assistant)
        } else {
            String::new()
        };

        let mut held = s.messages.split_off(index);
        let partial_assistant = was_generating && !partial.is_empty();
        if partial_assistant {
            held.push(store::StoredMessage::new("assistant", partial, Vec::new()));
        }
        let Some(latest_user) = held
            .first()
            .and_then(|message| (message.role == "user").then(|| message.clone()))
        else {
            s.messages.extend(held);
            return false;
        };
        let start_index = s.messages.len();
        s.edit_stash = Some(EditStash {
            conversation_id: conversation_id.clone(),
            start_index,
            messages: held,
            partial_assistant,
        });
        (s.messages.clone(), latest_user)
    };

    // Restore every attachment of the held user prompt to the composer tray.
    let mut restored = Vec::new();
    for (position, name) in latest_user.images.iter().enumerate() {
        if restored.len() >= MAX_ATTACHMENTS {
            break;
        }
        if let Some(path) = store::attachment_path(&conversation_id, name) {
            let file = gtk4::gio::File::for_path(path);
            if let Ok(mut attachment) = pending_from_file(&file) {
                attachment.display_name = latest_user
                    .image_names
                    .get(position)
                    .cloned()
                    .unwrap_or_else(|| "Attached image".to_string());
                restored.push(attachment);
            }
        }
    }
    let text_bodies = attached_file_bodies(&latest_user.content);
    for (position, name) in latest_user.files.iter().enumerate() {
        if restored.len() >= MAX_ATTACHMENTS {
            break;
        }
        if let Some((_, body)) = text_bodies.get(position) {
            restored.push(PendingAttachment::text(name.clone(), body.clone()));
        }
    }
    {
        let mut items = ui.pending.lock().unwrap();
        items.clear();
        items.extend(restored);
    }
    refresh_attachment_tray(&ui.tray, &ui.scroller, &ui.pending);

    ui.text_view.buffer().set_text(latest_user.shown_text());
    let buffer = ui.text_view.buffer();
    buffer.place_cursor(&buffer.end_iter());
    replay_history(&ui.chat, &conversation_id, &history);
    ui.chat.set_editing(true);
    ui.cancel_btn.set_visible(true);
    ui.action_btn.set_icon_name("mail-send-symbolic");
    ui.action_btn.set_tooltip_text(Some("Send message"));
    let limit = ui
        .state
        .lock()
        .map(|state| state.num_ctx)
        .unwrap_or(settings::DEFAULT_NUM_CTX);
    ui.meter.reset(limit);
    refresh_chat_details(
        &ui.details,
        &ui.state,
        &ui.conversations,
        &ui.current_id,
        &ui.model_dropdown,
        &ui.chat,
    );
    ui.text_view.grab_focus();
    true
}

/// Discard the edit draft and restore the held latest user message and answer.
/// Returns true when an edit was in progress.
pub(crate) fn cancel_edit(ui: &EditUi) -> bool {
    let Some(conversation_id) = ui.current_id.lock().unwrap().clone() else {
        return false;
    };
    let (stash, history) = {
        let mut s = match ui.state.lock() {
            Ok(state) => state,
            Err(_) => return false,
        };
        let Some(stash) = s.edit_stash.as_ref() else {
            return false;
        };
        if stash.conversation_id != conversation_id {
            return false;
        }
        let stash = s.edit_stash.take().unwrap();
        s.messages.extend(stash.messages.iter().cloned());
        s.current_assistant.clear();
        s.current_thinking.clear();
        s.is_generating = false;
        s.generating_id = None;
        (stash, s.messages.clone())
    };

    // A partial answer captured mid-stream was never written to the store, so
    // persist it before restoring the conversation view.
    if stash.partial_assistant {
        let mut persisted = None;
        {
            let mut items = ui.conversations.lock().unwrap();
            if let Some(conversation) = items
                .iter_mut()
                .find(|conversation| conversation.id == stash.conversation_id)
            {
                let keep = stash.start_index.min(conversation.messages.len());
                conversation.messages.truncate(keep);
                conversation.messages.extend(stash.messages.iter().cloned());
                let _ = store::save(conversation);
                persisted = Some(conversation.clone());
            }
        }
        if let Some(conversation) = persisted {
            ui.indexer.index(conversation);
            refresh_sidebar(&ui.sidebar, &ui.conversations, &ui.current_id);
        }
    }

    ui.pending.lock().unwrap().clear();
    refresh_attachment_tray(&ui.tray, &ui.scroller, &ui.pending);
    ui.text_view.buffer().set_text("");
    replay_history(&ui.chat, &stash.conversation_id, &history);
    ui.chat.set_editing(false);
    ui.cancel_btn.set_visible(false);
    ui.action_btn.set_icon_name("mail-send-symbolic");
    ui.action_btn.set_tooltip_text(Some("Send message"));
    let limit = ui
        .state
        .lock()
        .map(|state| state.num_ctx)
        .unwrap_or(settings::DEFAULT_NUM_CTX);
    ui.meter.reset(limit);
    refresh_chat_details(
        &ui.details,
        &ui.state,
        &ui.conversations,
        &ui.current_id,
        &ui.model_dropdown,
        &ui.chat,
    );
    true
}

/// Cancel edit mode only when it belongs to `conversation_id`.
pub(crate) fn cancel_edit_for(ui: &EditUi, conversation_id: &str) -> bool {
    let matches = ui
        .state
        .lock()
        .map(|state| {
            state
                .edit_stash
                .as_ref()
                .is_some_and(|stash| stash.conversation_id == conversation_id)
        })
        .unwrap_or(false);
    if matches { cancel_edit(ui) } else { false }
}

/// Rough local estimate used when the provider did not report usage.
///
/// ASCII text averages about four characters per token. CJK scripts average
/// close to one token per character, while other non-ASCII scripts sit in
/// between. Counting quarter-tokens keeps the result integral and cheap.

/// Rebuild the WebView log from stored history. Assistant answers use the
/// performance stored with them; answers from before metrics were saved, or
/// that were never measured, fall back to estimated token counts.
pub(crate) fn replay_history(
    chat: &renderer::ChatRenderer,
    conversation_id: &str,
    messages: &[store::StoredMessage],
) {
    chat.reset();
    for (index, message) in messages.iter().enumerate() {
        match message.role.as_str() {
            "user" => {
                let urls: Vec<String> = message
                    .images
                    .iter()
                    .filter_map(|name| attachment_url(conversation_id, name))
                    .collect();
                chat.add_user_with_attachments(message.shown_text(), &urls, &message.files, index);
            }
            "assistant" => {
                chat.begin_assistant(index);
                chat.append_delta(&message.content);
                chat.finish_assistant();
                let metrics = message.metrics.as_ref().map(ResponseMetrics::from);
                let estimated_input = messages[..index]
                    .iter()
                    .map(|message| estimate_tokens(&message.content))
                    .sum::<u64>();
                let estimated_output = estimate_tokens(&message.content);
                chat.set_response_metrics(
                    index,
                    &renderer::ResponseFooterMetrics {
                        input: metrics
                            .as_ref()
                            .and_then(ResponseMetrics::input_tokens)
                            .or(Some(estimated_input)),
                        output: metrics
                            .as_ref()
                            .and_then(ResponseMetrics::output_tokens)
                            .or(Some(estimated_output)),
                        total: metrics
                            .as_ref()
                            .and_then(ResponseMetrics::total_tokens)
                            .or(Some(estimated_input + estimated_output)),
                        generation: metrics.as_ref().and_then(metrics_generation_seconds),
                        first_token: metrics.as_ref().and_then(metrics_first_token_seconds),
                        speed: metrics.as_ref().and_then(metrics_speed),
                        prompt_speed: metrics.as_ref().and_then(metrics_prompt_speed),
                        load: metrics
                            .as_ref()
                            .and_then(|metrics| metrics.load_duration.map(nanos_to_secs)),
                    },
                );
            }
            _ => {}
        }
    }
}
