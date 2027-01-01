use super::*;

#[derive(Clone, Copy)]
pub(crate) enum DownloadFormat {
    Markdown,
    Json,
}

/// Save one conversation to a file chosen by the user.
pub(crate) fn download_conversation(
    window: &adw::ApplicationWindow,
    conversations: &Arc<Mutex<Vec<store::Conversation>>>,
    id: &str,
    format: DownloadFormat,
) {
    let conversation = {
        let items = conversations.lock().unwrap();
        items
            .iter()
            .find(|conversation| conversation.id == id)
            .cloned()
    };
    let Some(conversation) = conversation else {
        return;
    };
    let (bytes, extension, title) = match format {
        DownloadFormat::Markdown => (
            conversation.to_markdown().into_bytes(),
            "md",
            "Save conversation as Markdown",
        ),
        DownloadFormat::Json => (
            serde_json::to_vec_pretty(&conversation).unwrap_or_default(),
            "json",
            "Save conversation as JSON",
        ),
    };
    let file_name = format!("{}.{}", export_name(&conversation.title), extension);

    let dialog = gtk4::FileDialog::new();
    dialog.set_title(title);
    dialog.set_initial_name(Some(&file_name));
    let window = window.clone();
    gtk4::glib::spawn_future_local(async move {
        let file = match dialog.save_future(Some(&window)).await {
            Ok(file) => file,
            Err(_) => return,
        };
        if let Err(error) = file.replace_contents(
            &bytes,
            None,
            false,
            gtk4::gio::FileCreateFlags::REPLACE_DESTINATION,
            None::<&gtk4::gio::Cancellable>,
        ) {
            let alert = adw::AlertDialog::new(
                Some("Could not save conversation"),
                Some(&error.to_string()),
            );
            alert.add_response("ok", "OK");
            alert.set_close_response("ok");
            alert.present(Some(&window));
        }
    });
}
