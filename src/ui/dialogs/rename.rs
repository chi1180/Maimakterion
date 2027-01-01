use super::*;

/// Rename dialog shared by the header menu and the sidebar row menu.
pub(crate) fn rename_conversation_ui(
    window: &adw::ApplicationWindow,
    conversations: &Arc<Mutex<Vec<store::Conversation>>>,
    current_id: &Arc<Mutex<Option<String>>>,
    sidebar: &gtk4::ListBox,
    id: String,
) {
    let title = {
        let items = conversations.lock().unwrap();
        match items.iter().find(|conversation| conversation.id == id) {
            Some(conversation) => conversation.title.clone(),
            None => return,
        }
    };

    let entry = gtk4::Entry::new();
    entry.set_text(&title);
    entry.set_activates_default(true);
    entry.set_margin_top(8);
    entry.set_margin_bottom(8);

    let dialog = adw::AlertDialog::new(Some("Rename Conversation"), None);
    dialog.add_response("cancel", "Cancel");
    dialog.add_response("rename", "Rename");
    dialog.set_response_appearance("rename", adw::ResponseAppearance::Suggested);
    dialog.set_default_response(Some("rename"));
    dialog.set_close_response("cancel");
    dialog.set_extra_child(Some(&entry));
    {
        let conversations = conversations.clone();
        let current_id = current_id.clone();
        let sidebar = sidebar.clone();
        let entry = entry.clone();
        adw::prelude::AlertDialogExt::connect_response(
            &dialog,
            None,
            move |dialog: &adw::AlertDialog, response: &str| {
                if response == "rename" {
                    let title = entry.text().trim().to_string();
                    if !title.is_empty() {
                        let renamed = {
                            let mut items = conversations.lock().unwrap();
                            match items.iter_mut().find(|conversation| conversation.id == id) {
                                Some(conversation) => {
                                    conversation.title = title;
                                    conversation.touch();
                                    let _ = store::save(conversation);
                                    true
                                }
                                None => false,
                            }
                        };
                        if renamed {
                            refresh_sidebar(&sidebar, &conversations, &current_id);
                        }
                    }
                }
                dialog.close();
            },
        );
    }
    dialog.present(Some(window));
}
