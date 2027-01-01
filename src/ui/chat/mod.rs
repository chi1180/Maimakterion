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
            &self.meter,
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

mod begin;
mod cancel;
mod regenerate;
mod replay;

pub(crate) use begin::*;
pub(crate) use cancel::*;
pub(crate) use regenerate::*;
pub(crate) use replay::*;
