use super::*;

pub(crate) fn install(ctx: &UiContext, new_chat_btn: &gtk4::Button) {
    let state = ctx.state.clone();
    let chat = ctx.chat.clone();
    let current_id = ctx.current_id.clone();
    let sidebar_list = ctx.sidebar.clone();
    let think_action = ctx.think_action.clone();
    let think_chip = ctx.think_chip.clone();
    let context_meter = ctx.meter.clone();
    let pending = ctx.pending.clone();
    let attachment_tray = ctx.attachment_tray.clone();
    let attachment_scroller = ctx.attachment_scroller.clone();
    let chat_details = ctx.details.clone();
    let model_dropdown = ctx.model_dropdown.clone();
    let conversations = ctx.conversations.clone();
    let edit_ui = ctx.edit_ui.clone();
    let window = ctx.window.clone();
    let indexer = ctx.indexer.clone();
    let view = ctx.view.clone();
    // New chat clears the in-memory conversation and the rendered log. The
    // action is also reachable from Ctrl+N.
    let new_chat_action = gtk4::gio::SimpleAction::new("new-chat", None);
    {
        let state_new = state.clone();
        let chat_new = chat.clone();
        let current_id_new = current_id.clone();
        let sidebar_new = sidebar_list.clone();
        let think_action_new = think_action.clone();
        let think_chip_new = think_chip.clone();
        let meter_new = context_meter.clone();
        let pending_new = pending.clone();
        let tray_new = attachment_tray.clone();
        let scroller_new = attachment_scroller.clone();
        let details_new = chat_details.clone();
        let model_new = model_dropdown.clone();
        let conversations_new = conversations.clone();
        let edit_ui_new = edit_ui.clone();
        new_chat_action.connect_activate(move |_, _| {
            // Leaving edit mode for a fresh chat restores the held exchange.
            cancel_edit(&edit_ui_new);
            let mut state = match state_new.lock() {
                Ok(state) => state,
                Err(_) => return,
            };
            if state.is_generating {
                return;
            }
            state.messages.clear();
            state.current_assistant.clear();
            state.current_thinking.clear();
            state.generating_id = None;
            let thinking_supported = state.supports_thinking;
            state.think = thinking_supported;
            let limit = state.num_ctx;
            drop(state);
            *current_id_new.lock().unwrap() = None;
            pending_new.lock().unwrap().clear();
            refresh_attachment_tray(&tray_new, &scroller_new, &pending_new);
            chat_new.reset();
            meter_new.reset(limit);
            sidebar_new.unselect_all();
            think_action_new.set_state(&gtk4::glib::Variant::from(thinking_supported));
            set_think_chip(&think_chip_new, thinking_supported);
            refresh_chat_details(
                &details_new,
                &meter_new,
                &state_new,
                &conversations_new,
                &current_id_new,
                &model_new,
                &chat_new,
            );
        });
    }
    window.add_action(&new_chat_action);
    {
        let action = new_chat_action.clone();
        new_chat_btn.connect_clicked(move |_| action.activate(None));
    }

    // AdwActionRow consumes its own clicks, so ListBox never emits
    // row-activated. Selection still changes on click, which is enough to
    // load a conversation; the current-id guard keeps programmatic
    // re-selection (after a sidebar refresh) from reloading it.
    {
        let view = view.clone();
        sidebar_list.connect_row_selected(move |list, row| {
            let Some(row) = row else {
                return;
            };
            // Section labels are not selectable, so they never reach this
            // point. `row_position` counts only selectable rows, which keeps
            // the position aligned with the conversations vector even while
            // search or the collapsed Pinned section hides rows.
            let Some(index) = row_position(list, row) else {
                return;
            };
            let conversation = {
                let items = view.conversations.lock().unwrap();
                match items.get(index) {
                    Some(conversation) => conversation.clone(),
                    None => return,
                }
            };
            if view.current_id.lock().unwrap().as_deref() == Some(conversation.id.as_str()) {
                return;
            }
            view.open_conversation(&conversation, None);
            list.select_row(Some(row));
        });
    }

    // Rename and delete are also reachable from the header menu, where they
    // act on the selected conversation.
    let rename_action = gtk4::gio::SimpleAction::new("rename-conversation", None);
    {
        let conversations = conversations.clone();
        let current_id = current_id.clone();
        let sidebar = sidebar_list.clone();
        let window = window.clone();
        rename_action.connect_activate(move |_, _| {
            let Some(id) = current_id.lock().unwrap().clone() else {
                return;
            };
            rename_conversation_ui(&window, &conversations, &current_id, &sidebar, id);
        });
    }
    window.add_action(&rename_action);

    let delete_action = gtk4::gio::SimpleAction::new("delete-conversation", None);
    {
        let conversations = conversations.clone();
        let current_id = current_id.clone();
        let state_delete = state.clone();
        let chat_delete = chat.clone();
        let sidebar = sidebar_list.clone();
        let meter_delete = context_meter.clone();
        let pending_delete = pending.clone();
        let tray_delete = attachment_tray.clone();
        let scroller_delete = attachment_scroller.clone();
        let details_delete = chat_details.clone();
        let model_delete = model_dropdown.clone();
        let window = window.clone();
        let indexer = indexer.clone();
        let edit_ui_delete = edit_ui.clone();
        delete_action.connect_activate(move |_, _| {
            let Some(id) = current_id.lock().unwrap().clone() else {
                return;
            };
            cancel_edit_for(&edit_ui_delete, &id);
            delete_conversation_ui(
                &window,
                &state_delete,
                &conversations,
                &current_id,
                &sidebar,
                &chat_delete,
                &meter_delete,
                &pending_delete,
                &tray_delete,
                &scroller_delete,
                &details_delete,
                &model_delete,
                &indexer,
                id,
            );
        });
    }
    window.add_action(&delete_action);

}
