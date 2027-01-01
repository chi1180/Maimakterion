use super::*;

pub(crate) fn install(ctx: &UiContext) {
    let state = ctx.state.clone();
    let chat = ctx.chat.clone();
    let current_id = ctx.current_id.clone();
    let sidebar_list = ctx.sidebar.clone();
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
    let download_md_action =
        gtk4::gio::SimpleAction::new("sidebar-download-md", Some(gtk4::glib::VariantTy::STRING));
    {
        let conversations = conversations.clone();
        let window = window.clone();
        download_md_action.connect_activate(move |_, parameter| {
            let Some(id) = parameter.and_then(|parameter| parameter.str()) else {
                return;
            };
            download_conversation(&window, &conversations, id, DownloadFormat::Markdown);
        });
    }
    window.add_action(&download_md_action);

    let download_json_action =
        gtk4::gio::SimpleAction::new("sidebar-download-json", Some(gtk4::glib::VariantTy::STRING));
    {
        let conversations = conversations.clone();
        let window = window.clone();
        download_json_action.connect_activate(move |_, parameter| {
            let Some(id) = parameter.and_then(|parameter| parameter.str()) else {
                return;
            };
            download_conversation(&window, &conversations, id, DownloadFormat::Json);
        });
    }
    window.add_action(&download_json_action);

    let pin_action =
        gtk4::gio::SimpleAction::new("sidebar-pin", Some(gtk4::glib::VariantTy::STRING));
    {
        let conversations = conversations.clone();
        let current_id = current_id.clone();
        let sidebar = sidebar_list.clone();
        pin_action.connect_activate(move |_, parameter| {
            let Some(id) = parameter.and_then(|parameter| parameter.str()) else {
                return;
            };
            {
                let mut items = conversations.lock().unwrap();
                if let Some(conversation) =
                    items.iter_mut().find(|conversation| conversation.id == id)
                {
                    conversation.pinned = !conversation.pinned;
                    let _ = store::save(conversation);
                }
            }
            refresh_sidebar(&sidebar, &conversations, &current_id);
        });
    }
    window.add_action(&pin_action);

    let sidebar_rename_action =
        gtk4::gio::SimpleAction::new("sidebar-rename", Some(gtk4::glib::VariantTy::STRING));
    {
        let conversations = conversations.clone();
        let current_id = current_id.clone();
        let sidebar = sidebar_list.clone();
        let window = window.clone();
        sidebar_rename_action.connect_activate(move |_, parameter| {
            let Some(id) = parameter.and_then(|parameter| parameter.str()) else {
                return;
            };
            rename_conversation_ui(
                &window,
                &conversations,
                &current_id,
                &sidebar,
                id.to_string(),
            );
        });
    }
    window.add_action(&sidebar_rename_action);

    let sidebar_delete_action =
        gtk4::gio::SimpleAction::new("sidebar-delete", Some(gtk4::glib::VariantTy::STRING));
    {
        let conversations = conversations.clone();
        let current_id = current_id.clone();
        let state = state.clone();
        let chat = chat.clone();
        let sidebar = sidebar_list.clone();
        let meter = context_meter.clone();
        let pending = pending.clone();
        let tray = attachment_tray.clone();
        let scroller = attachment_scroller.clone();
        let details = chat_details.clone();
        let model = model_dropdown.clone();
        let window = window.clone();
        let indexer = indexer.clone();
        let edit_ui_delete = edit_ui.clone();
        sidebar_delete_action.connect_activate(move |_, parameter| {
            let Some(id) = parameter.and_then(|parameter| parameter.str()) else {
                return;
            };
            cancel_edit_for(&edit_ui_delete, id);
            delete_conversation_ui(
                &window,
                &state,
                &conversations,
                &current_id,
                &sidebar,
                &chat,
                &meter,
                &pending,
                &tray,
                &scroller,
                &details,
                &model,
                &indexer,
                id.to_string(),
            );
        });
    }
    window.add_action(&sidebar_delete_action);
}
