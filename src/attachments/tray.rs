use super::*;

pub(crate) fn add_pending(
    window: &adw::ApplicationWindow,
    pending: &Arc<Mutex<Vec<PendingAttachment>>>,
    tray: &gtk4::Box,
    scroller: &gtk4::ScrolledWindow,
    attachment: PendingAttachment,
) {
    {
        let mut items = pending.lock().unwrap();
        if items.len() >= MAX_ATTACHMENTS {
            drop(items);
            show_attachment_error(
                window,
                &format!("You can attach at most {MAX_ATTACHMENTS} files per message."),
            );
            return;
        }
        items.push(attachment);
    }
    refresh_attachment_tray(tray, scroller, pending);
}

pub(crate) fn refresh_attachment_tray(
    tray: &gtk4::Box,
    scroller: &gtk4::ScrolledWindow,
    pending: &Arc<Mutex<Vec<PendingAttachment>>>,
) {
    while let Some(child) = tray.first_child() {
        tray.remove(&child);
    }
    let items = pending.lock().unwrap();
    scroller.set_visible(!items.is_empty());

    for attachment in items.iter() {
        let chip = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
        chip.add_css_class("attachment-chip");

        match &attachment.kind {
            PendingKind::Image { texture, .. } => {
                let picture = gtk4::Picture::for_paintable(texture);
                picture.set_content_fit(gtk4::ContentFit::Cover);
                picture.set_size_request(40, 40);
                chip.append(&picture);
            }
            PendingKind::Text(_) => {
                let icon = gtk4::Image::from_icon_name("text-x-generic-symbolic");
                icon.set_pixel_size(24);
                chip.append(&icon);
            }
        }

        let label = gtk4::Label::new(Some(&attachment.display_name));
        label.set_ellipsize(gtk4::pango::EllipsizeMode::Middle);
        label.set_max_width_chars(18);
        chip.append(&label);

        let remove = gtk4::Button::from_icon_name("window-close-symbolic");
        remove.add_css_class("flat");
        remove.set_tooltip_text(Some("Remove attachment"));
        {
            let id = attachment.id.clone();
            let pending = pending.clone();
            let tray = tray.clone();
            let scroller = scroller.clone();
            remove.connect_clicked(move |_| {
                pending
                    .lock()
                    .unwrap()
                    .retain(|attachment| attachment.id != id);
                refresh_attachment_tray(&tray, &scroller, &pending);
            });
        }
        chip.append(&remove);
        tray.append(&chip);
    }
}
