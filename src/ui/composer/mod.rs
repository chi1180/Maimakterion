//! Composer action handlers.

use crate::app::AppState;
use crate::attachments::{
    PendingAttachment, PendingKind, add_pending, attachment_url, fenced_block, pending_from_file,
    pick_attachments, refresh_attachment_tray, show_attachment_error,
};
use crate::ollama::{request_capabilities, spawn_chat};
use crate::store;
use crate::ui::context::UiContext;
use crate::ui::details::{refresh_chat_details, set_think_chip};
use crate::ui::models::{model_names, selected_model};
use crate::ui::sidebar::refresh_sidebar;
use gtk4::prelude::*;
use std::sync::{Arc, Mutex};

pub(crate) const INPUT_HINT: &str = "Enter to send · Shift+Enter for newline";
const BUSY_ELSEWHERE_HINT: &str = "Another chat is generating — wait or switch back to stop it";

/// Keeps the composer consistent with who owns the active generation. While
/// another conversation is generating, the whole composer is disabled and
/// explains why instead of showing a stop button for a request the user is
/// not looking at.
#[allow(clippy::too_many_arguments)]
pub(crate) fn refresh_composer_state(
    state: &Arc<Mutex<AppState>>,
    current_id: &Arc<Mutex<Option<String>>>,
    text_view: &gtk4::TextView,
    add_menu_btn: &gtk4::MenuButton,
    model_dropdown: &gtk4::DropDown,
    cancel_btn: &gtk4::Button,
    action_btn: &gtk4::Button,
    hint_label: &gtk4::Label,
) {
    let current = current_id.lock().unwrap().clone();
    let (locked, generating_here) = {
        let s = state.lock().unwrap();
        let target = s.generating_id.as_deref();
        let generating_here = s.is_generating && target.is_some() && target == current.as_deref();
        let locked = s.is_generating && target.is_some() && target != current.as_deref();
        (locked, generating_here)
    };
    text_view.set_sensitive(!locked);
    add_menu_btn.set_sensitive(!locked);
    cancel_btn.set_sensitive(!locked);
    let has_models = !model_names(model_dropdown).is_empty();
    model_dropdown.set_sensitive(!locked && has_models);
    action_btn.set_sensitive(!locked);
    if locked {
        action_btn.set_icon_name("mail-send-symbolic");
        action_btn.set_tooltip_text(Some(BUSY_ELSEWHERE_HINT));
        hint_label.set_text(BUSY_ELSEWHERE_HINT);
    } else if generating_here {
        action_btn.set_icon_name("media-playback-stop-symbolic");
        action_btn.set_tooltip_text(Some("Stop generating"));
        hint_label.set_text(INPUT_HINT);
    } else {
        action_btn.set_icon_name("mail-send-symbolic");
        action_btn.set_tooltip_text(Some("Send message"));
        hint_label.set_text(INPUT_HINT);
    }
}

mod attach;
mod keys;
mod model;
mod send;

pub(crate) use attach::*;
pub(crate) use keys::*;
pub(crate) use model::*;
pub(crate) use send::*;
