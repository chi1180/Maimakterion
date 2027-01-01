use super::*;

pub(crate) fn connect_orb_state(ctx: &UiContext) {
    // The last answer's orb mirrors the composer: "listening" while the field
    // has text, "idle" once it is empty.
    {
        let chat_composer = ctx.chat.clone();
        ctx.text_view.buffer().connect_changed(move |buffer| {
            let state = if buffer.char_count() == 0 {
                "idle"
            } else {
                "listening"
            };
            chat_composer.set_composer_state(state);
        });
    }
}

pub(crate) fn register_add_file_action(ctx: &UiContext) {
    // File picker for images and text files, exposed through the "+" menu.
    let add_file_action = gtk4::gio::SimpleAction::new("add-file", None);
    {
        let window = ctx.window.clone();
        let pending = ctx.pending.clone();
        let tray = ctx.attachment_tray.clone();
        let scroller = ctx.attachment_scroller.clone();
        add_file_action.connect_activate(move |_, _| {
            pick_attachments(&window, &pending, &tray, &scroller);
        });
    }
    ctx.window.add_action(&add_file_action);
}

pub(crate) fn install_drop_targets(ctx: &UiContext) {
    // Drag and drop: files from a file manager, or an image dragged from
    // another application.
    {
        let window_files = ctx.window.clone();
        let pending_files = ctx.pending.clone();
        let tray_files = ctx.attachment_tray.clone();
        let scroller_files = ctx.attachment_scroller.clone();
        let files_target = gtk4::DropTarget::new(
            gtk4::gdk::FileList::static_type(),
            gtk4::gdk::DragAction::COPY,
        );
        files_target.connect_drop(move |_, value, _x, _y| {
            let Ok(files) = value.get::<gtk4::gdk::FileList>() else {
                return false;
            };
            // `connect_drop` is an `Fn`, so make fresh handles per drop.
            let window = window_files.clone();
            let pending = pending_files.clone();
            let tray = tray_files.clone();
            let scroller = scroller_files.clone();
            let mut error = None;
            for file in files.files() {
                match pending_from_file(&file) {
                    Ok(attachment) => add_pending(&window, &pending, &tray, &scroller, attachment),
                    Err(message) => error = Some(message),
                }
            }
            if let Some(message) = error {
                show_attachment_error(&window, &message);
            }
            true
        });
        ctx.text_view.add_controller(files_target);

        let window_texture = ctx.window.clone();
        let pending_texture = ctx.pending.clone();
        let tray_texture = ctx.attachment_tray.clone();
        let scroller_texture = ctx.attachment_scroller.clone();
        let texture_target = gtk4::DropTarget::new(
            gtk4::gdk::Texture::static_type(),
            gtk4::gdk::DragAction::COPY,
        );
        texture_target.connect_drop(move |_, value, _x, _y| {
            let Ok(texture) = value.get::<gtk4::gdk::Texture>() else {
                return false;
            };
            let window = window_texture.clone();
            let pending = pending_texture.clone();
            let tray = tray_texture.clone();
            let scroller = scroller_texture.clone();
            let bytes = texture.save_to_png_bytes().as_ref().to_vec();
            let attachment = PendingAttachment::image(
                "Dropped image".to_string(),
                bytes,
                texture,
                "png".to_string(),
            );
            add_pending(&window, &pending, &tray, &scroller, attachment);
            true
        });
        ctx.text_view.add_controller(texture_target);
    }
}

