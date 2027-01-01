use super::*;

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
        meter,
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
