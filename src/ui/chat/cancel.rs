use super::*;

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
        &ui.meter,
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
