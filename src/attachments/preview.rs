use super::*;

/// Resolve a preview request against the current conversation and show it.
/// Text bodies are recovered from the stored message; images are loaded
/// from their stored blobs.
pub(crate) fn show_attachment_preview(
    window: &adw::ApplicationWindow,
    conversations: &Arc<Mutex<Vec<store::Conversation>>>,
    current_id: &Arc<Mutex<Option<String>>>,
    index: usize,
    kind: renderer::PreviewKind,
    position: usize,
) {
    use renderer::PreviewKind;

    enum Resolved {
        Text { name: String, body: String },
        Image { path: std::path::PathBuf },
    }

    let resolved = {
        let Some(id) = current_id.lock().unwrap().clone() else {
            return;
        };
        let items = conversations.lock().unwrap();
        let Some(conversation) = items.iter().find(|conversation| conversation.id == id) else {
            return;
        };
        let Some(message) = conversation.messages.get(index) else {
            return;
        };
        match kind {
            PreviewKind::Text => {
                let Some(name) = message.files.get(position).cloned() else {
                    return;
                };
                match attached_file_at(&message.content, position) {
                    Some((_, body)) => Resolved::Text { name, body },
                    None => {
                        drop(items);
                        show_attachment_error(
                            window,
                            &format!("{name} could not be read from the stored message."),
                        );
                        return;
                    }
                }
            }
            PreviewKind::Image => {
                let Some(name) = message.images.get(position) else {
                    return;
                };
                let Some(path) = store::attachment_path(&conversation.id, name) else {
                    return;
                };
                Resolved::Image { path }
            }
        }
    };

    match resolved {
        Resolved::Text { name, body } => show_text_file_preview(window, &name, &body),
        Resolved::Image { path } => show_image_preview(window, &path),
    }
}

/// Dialog shell shared by the attachment previews: title bar over the
/// given content, twice the original 640×480 preview size. There is no
/// Close button; Esc dismisses the dialog.
pub(crate) fn preview_dialog(
    window: &adw::ApplicationWindow,
    title: &str,
    content: &gtk4::Widget,
    header_start: Option<&gtk4::Widget>,
) {
    let toolbar = adw::ToolbarView::new();
    let header = adw::HeaderBar::new();
    if let Some(start) = header_start {
        header.pack_start(start);
    }
    toolbar.add_top_bar(&header);
    toolbar.set_content(Some(content));

    let dialog = adw::Dialog::builder()
        .title(title.to_string())
        .content_width(1280)
        .content_height(960)
        .child(&toolbar)
        .build();
    dialog.present(Some(window));
}

pub(crate) fn show_text_file_preview(window: &adw::ApplicationWindow, name: &str, body: &str) {
    let buffer = gtk4::TextBuffer::new(None);
    buffer.set_text(body);
    let view = gtk4::TextView::with_buffer(&buffer);
    view.set_editable(false);
    view.set_cursor_visible(false);
    view.set_monospace(true);
    view.set_wrap_mode(gtk4::WrapMode::WordChar);
    view.set_top_margin(12);
    view.set_bottom_margin(12);
    view.set_left_margin(12);
    view.set_right_margin(12);

    let scroller = gtk4::ScrolledWindow::new();
    scroller.set_policy(gtk4::PolicyType::Automatic, gtk4::PolicyType::Automatic);
    scroller.set_child(Some(&view));

    preview_dialog(window, name, scroller.upcast_ref(), None);
}
