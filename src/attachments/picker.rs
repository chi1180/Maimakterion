use super::*;

/// File picker for images and text files, used by the composer's "+" menu.
pub(crate) fn pick_attachments(
    window: &adw::ApplicationWindow,
    pending: &Arc<Mutex<Vec<PendingAttachment>>>,
    tray: &gtk4::Box,
    scroller: &gtk4::ScrolledWindow,
) {
    let dialog = gtk4::FileDialog::new();
    dialog.set_title("Attach files");
    dialog.set_accept_label(Some("Attach"));

    let filter = gtk4::FileFilter::new();
    filter.set_name(Some("Images and text files"));
    filter.add_mime_type("image/*");
    filter.add_mime_type("text/*");
    filter.add_mime_type("application/json");
    filter.add_mime_type("application/xml");
    let all = gtk4::FileFilter::new();
    all.set_name(Some("All files"));
    all.add_pattern("*");

    let filters = gtk4::gio::ListStore::new::<gtk4::FileFilter>();
    filters.append(&filter);
    filters.append(&all);
    dialog.set_filters(Some(&filters));
    dialog.set_default_filter(Some(&filter));

    let window_for_open = window.clone();
    let window = window.clone();
    let pending = pending.clone();
    let tray = tray.clone();
    let scroller = scroller.clone();
    gtk4::glib::spawn_future_local(async move {
        let files = dialog.open_multiple_future(Some(&window_for_open)).await;
        let Ok(list) = files else {
            return;
        };
        let mut error = None;
        for index in 0..list.n_items() {
            let Some(item) = list.item(index) else {
                continue;
            };
            let Ok(file) = item.downcast::<gtk4::gio::File>() else {
                continue;
            };
            match pending_from_file(&file) {
                Ok(attachment) => add_pending(&window, &pending, &tray, &scroller, attachment),
                Err(message) => error = Some(message),
            }
        }
        if let Some(message) = error {
            show_attachment_error(&window, &message);
        }
    });
}
