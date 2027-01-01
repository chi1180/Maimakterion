use super::*;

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
        &ui.meter,
        &ui.state,
        &ui.conversations,
        &ui.current_id,
        &ui.model_dropdown,
        &ui.chat,
    );
    ui.text_view.grab_focus();
    true
}
