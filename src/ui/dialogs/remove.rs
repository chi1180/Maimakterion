use super::*;

/// Delete confirmation shared by the header menu and the sidebar row menu.
#[allow(clippy::too_many_arguments)]
pub(crate) fn delete_conversation_ui(
    window: &adw::ApplicationWindow,
    state: &Arc<Mutex<AppState>>,
    conversations: &Arc<Mutex<Vec<store::Conversation>>>,
    current_id: &Arc<Mutex<Option<String>>>,
    sidebar: &gtk4::ListBox,
    chat: &renderer::ChatRenderer,
    meter: &ContextMeter,
    pending: &Arc<Mutex<Vec<PendingAttachment>>>,
    tray: &gtk4::Box,
    scroller: &gtk4::ScrolledWindow,
    details: &ChatDetails,
    model_dropdown: &gtk4::DropDown,
    indexer: &search::Indexer,
    id: String,
) {
    let is_current = current_id.lock().unwrap().as_deref() == Some(id.as_str());
    let is_generating_target = state
        .lock()
        .map(|state| {
            state.is_generating
                && (state.generating_id.as_deref() == Some(id.as_str())
                    || (is_current && state.generating_id.is_none()))
        })
        .unwrap_or(false);
    if is_generating_target {
        return;
    }
    let title = {
        let items = conversations.lock().unwrap();
        match items.iter().find(|conversation| conversation.id == id) {
            Some(conversation) if !conversation.title.is_empty() => conversation.title.clone(),
            _ => "this conversation".to_string(),
        }
    };

    let dialog = adw::AlertDialog::new(
        Some("Delete Conversation?"),
        Some(&format!("“{title}” will be permanently deleted.")),
    );
    dialog.add_response("cancel", "Cancel");
    dialog.add_response("delete", "Delete");
    dialog.set_response_appearance("delete", adw::ResponseAppearance::Destructive);
    dialog.set_close_response("cancel");
    {
        let conversations = conversations.clone();
        let current_id = current_id.clone();
        let state = state.clone();
        let chat = chat.clone();
        let sidebar = sidebar.clone();
        let meter = meter.clone();
        let pending = pending.clone();
        let tray = tray.clone();
        let scroller = scroller.clone();
        let details = details.clone();
        let model_dropdown = model_dropdown.clone();
        let indexer = indexer.clone();
        adw::prelude::AlertDialogExt::connect_response(
            &dialog,
            None,
            move |dialog: &adw::AlertDialog, response: &str| {
                if response == "delete" {
                    {
                        let mut items = conversations.lock().unwrap();
                        items.retain(|conversation| conversation.id != id);
                    }
                    store::delete(&id);
                    indexer.remove(id.clone());
                    if is_current {
                        *current_id.lock().unwrap() = None;
                        if let Ok(mut state) = state.lock() {
                            state.messages.clear();
                            // A background answer for another conversation
                            // keeps owning the active request state.
                            if !state.is_generating {
                                state.current_assistant.clear();
                                state.current_thinking.clear();
                                state.generating_id = None;
                            }
                        }
                        chat.reset();
                        let limit = state
                            .lock()
                            .map(|state| state.num_ctx)
                            .unwrap_or(settings::DEFAULT_NUM_CTX);
                        meter.reset(limit);
                        sidebar.unselect_all();
                        pending.lock().unwrap().clear();
                        refresh_attachment_tray(&tray, &scroller, &pending);
                    }
                    refresh_sidebar(&sidebar, &conversations, &current_id);
                    refresh_chat_details(
                        &details,
                        &meter,
                        &state,
                        &conversations,
                        &current_id,
                        &model_dropdown,
                        &chat,
                    );
                }
                dialog.close();
            },
        );
    }
    dialog.present(Some(window));
}
