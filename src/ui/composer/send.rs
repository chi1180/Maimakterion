use super::*;

pub(crate) fn connect_send_button(ctx: &UiContext) {
    let state_action = ctx.state.clone();
    let tx_action = ctx.tx.clone();
    let text_view_action = ctx.text_view.clone();
    let chat_action = ctx.chat.clone();
    let model_dropdown_action = ctx.model_dropdown.clone();
    let action_btn_action = ctx.action_btn.clone();
    let cancel_btn_action = ctx.cancel_btn.clone();
    let add_menu_btn_action = ctx.add_menu_btn.clone();
    let hint_label_action = ctx.hint_label.clone();
    let conversations_send = ctx.conversations.clone();
    let current_id_send = ctx.current_id.clone();
    let sidebar_send = ctx.sidebar.clone();
    let meter_send = ctx.meter.clone();
    let pending_send = ctx.pending.clone();
    let tray_send = ctx.attachment_tray.clone();
    let scroller_send = ctx.attachment_scroller.clone();
    let details_send = ctx.details.clone();
    let indexer_send = ctx.indexer.clone();
    ctx.action_btn.connect_clicked(move |_| {
        // If generating, stop
        {
            let s = state_action.lock().unwrap();
            if s.is_generating {
                if let Ok(mut cf) = s.cancel_flag.lock() {
                    *cf = true;
                }
                return;
            }
        }
        // Send
        let buf = text_view_action.buffer();
        let start = buf.start_iter();
        let end = buf.end_iter();
        let text = buf.text(&start, &end, false).to_string();
        let text = text.trim().to_string();
        let pending_items = pending_send.lock().unwrap().clone();
        if text.is_empty() && pending_items.is_empty() {
            return;
        }
        let Some(model_name) = selected_model(&model_dropdown_action) else {
            return;
        };

        let has_images = pending_items
            .iter()
            .any(|attachment| matches!(attachment.kind, PendingKind::Image { .. }));
        let supports_vision = state_action
            .lock()
            .map(|state| state.supports_vision)
            .unwrap_or(false);
        if has_images && !supports_vision {
            chat_action.add_error(
                "This model does not accept images. Choose a vision model or remove the images.",
            );
            return;
        }

        // Text attachments are inlined into the prompt so they replay from the
        // stored message with no extra blob. The log shows only their names.
        let mut content = text.clone();
        let mut text_files = Vec::new();
        for attachment in &pending_items {
            if let PendingKind::Text(file_text) = &attachment.kind {
                text_files.push(attachment.display_name.clone());
                if !content.is_empty() {
                    content.push_str("\n\n");
                }
                content.push_str(&format!("Attached file: {}\n\n", attachment.display_name));
                content.push_str(&fenced_block(file_text));
            }
        }

        // Once the edited prompt is being sent, the held exchange is replaced
        // rather than restored, so drop the stash now.
        let edit_stash = state_action
            .lock()
            .ok()
            .and_then(|mut state| state.edit_stash.take());

        let think = state_action
            .lock()
            .map(|state| state.think)
            .unwrap_or(false);

        // The conversation must exist before images are written to its own
        // attachment directory.
        let (conversation_id, image_names, image_display_names) = {
            let mut items = conversations_send.lock().unwrap();
            let mut id_guard = current_id_send.lock().unwrap();
            let existing = id_guard
                .as_ref()
                .and_then(|id| items.iter().position(|conversation| conversation.id == *id));
            let index = match existing {
                Some(index) => index,
                None => {
                    let mut conversation = store::Conversation::new(Some(model_name.clone()));
                    conversation.think = think;
                    items.push(conversation);
                    let index = items.len() - 1;
                    *id_guard = Some(items[index].id.clone());
                    index
                }
            };
            let id = items[index].id.clone();

            let mut image_names = Vec::new();
            let mut image_display_names = Vec::new();
            for attachment in &pending_items {
                if let PendingKind::Image {
                    bytes, extension, ..
                } = &attachment.kind
                {
                    let name = format!("{}.{}", attachment.id, extension);
                    if store::save_attachment(&id, &name, bytes).is_ok() {
                        image_names.push(name);
                        image_display_names.push(attachment.display_name.clone());
                    }
                }
            }

            let conversation = &mut items[index];
            if let Some(stash) = edit_stash.as_ref() {
                if stash.conversation_id == id {
                    let keep = stash.start_index.min(conversation.messages.len());
                    conversation.messages.truncate(keep);
                }
            }
            if conversation.title.is_empty() {
                let title_source = if text.is_empty() {
                    pending_items
                        .first()
                        .map(|attachment| attachment.display_name.as_str())
                        .unwrap_or("Attachment")
                } else {
                    text.as_str()
                };
                conversation.set_title_from(title_source);
            }
            conversation.model = Some(model_name.clone());
            conversation.think = think;
            conversation.push_message(
                store::StoredMessage::new("user", content.clone(), image_names.clone())
                    .with_image_names(image_display_names.clone())
                    .with_attachments(text.clone(), text_files.clone()),
            );
            let _ = store::save(conversation);
            indexer_send.index(conversation.clone());
            (id, image_names, image_display_names)
        };

        let (request_id, history_snapshot, cancel_flag, ollama_url, num_ctx, think_option) = {
            let mut s = state_action.lock().unwrap();
            // Each request gets its own cancel flag; retire the previous one
            // and ignore its late events via the request id.
            if let Ok(mut cf) = s.cancel_flag.lock() {
                *cf = true;
            }
            s.cancel_flag = Arc::new(Mutex::new(false));
            s.is_generating = true;
            s.generating_id = Some(conversation_id.clone());
            s.current_assistant.clear();
            s.current_thinking.clear();
            s.edit_stash = None;
            s.active_request = s.active_request.wrapping_add(1);
            let request_id = s.active_request;
            s.messages.push(
                store::StoredMessage::new("user", content.clone(), image_names.clone())
                    .with_image_names(image_display_names)
                    .with_attachments(text.clone(), text_files.clone()),
            );
            let think_option = if s.supports_thinking && !s.think {
                Some(false)
            } else {
                None
            };
            (
                request_id,
                s.messages.clone(),
                s.cancel_flag.clone(),
                s.ollama_url.clone(),
                s.num_ctx,
                think_option,
            )
        };
        let (user_index, limit) = {
            let s = state_action.lock().unwrap();
            (s.messages.len().saturating_sub(1), s.num_ctx)
        };
        refresh_sidebar(&sidebar_send, &conversations_send, &current_id_send);
        meter_send.reset(limit);
        refresh_chat_details(
            &details_send,
            &meter_send,
            &state_action,
            &conversations_send,
            &current_id_send,
            &model_dropdown_action,
            &chat_action,
        );

        pending_send.lock().unwrap().clear();
        refresh_attachment_tray(&tray_send, &scroller_send, &pending_send);
        text_view_action.buffer().set_text("");
        let urls: Vec<String> = image_names
            .iter()
            .filter_map(|name| attachment_url(&conversation_id, name))
            .collect();
        cancel_btn_action.set_visible(false);
        chat_action.set_editing(false);
        chat_action.add_user_with_attachments(&text, &urls, &text_files, user_index);
        chat_action.begin_assistant(user_index + 1);
        refresh_composer_state(
            &state_action,
            &current_id_send,
            &text_view_action,
            &add_menu_btn_action,
            &model_dropdown_action,
            &cancel_btn_action,
            &action_btn_action,
            &hint_label_action,
        );

        spawn_chat(
            tx_action.clone(),
            model_name,
            Some(conversation_id),
            request_id,
            ollama_url,
            num_ctx,
            history_snapshot,
            cancel_flag,
            think_option,
        );
    });
}
