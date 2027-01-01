use super::*;

pub(crate) fn connect_cancel_button(ctx: &UiContext) {
    let edit_ui_cancel = ctx.edit_ui.clone();
    ctx.cancel_btn.connect_clicked(move |_| {
        crate::ui::chat::cancel_edit(&edit_ui_cancel);
    });
}

pub(crate) fn install_key_controller(ctx: &UiContext) {
    // Enter to send, Shift+Enter for newline, Ctrl+V attaches a clipboard image
    // instead of pasting pixels into the text field.
    let key_controller = gtk4::EventControllerKey::new();
    {
        let action_btn_kc = ctx.action_btn.clone();
        let state_kc = ctx.state.clone();
        let pending_kc = ctx.pending.clone();
        let tray_kc = ctx.attachment_tray.clone();
        let scroller_kc = ctx.attachment_scroller.clone();
        let window_kc = ctx.window.clone();
        key_controller.connect_key_pressed(move |_, key, _code, modifier| {
            if key == gtk4::gdk::Key::v && modifier.contains(gtk4::gdk::ModifierType::CONTROL_MASK)
            {
                if let Some(clipboard) =
                    gtk4::gdk::Display::default().map(|display| display.clipboard())
                {
                    let formats = clipboard.formats();
                    // Prefer normal text paste when the clipboard also carries
                    // text; only attach when it is a pure image.
                    if formats.contains_type(gtk4::gdk::Texture::static_type())
                        && !formats.contains_type(gtk4::glib::types::Type::STRING)
                        && !formats.contain_mime_type("text/plain")
                    {
                        let pending = pending_kc.clone();
                        let tray = tray_kc.clone();
                        let scroller = scroller_kc.clone();
                        let window = window_kc.clone();
                        let texture = clipboard.read_texture_future();
                        gtk4::glib::spawn_future_local(async move {
                            if let Ok(Some(texture)) = texture.await {
                                let bytes = texture.save_to_png_bytes().as_ref().to_vec();
                                let attachment = PendingAttachment::image(
                                    "Pasted image".to_string(),
                                    bytes,
                                    texture,
                                    "png".to_string(),
                                );
                                add_pending(&window, &pending, &tray, &scroller, attachment);
                            }
                        });
                        return gtk4::glib::Propagation::Stop;
                    }
                }
            }
            if key == gtk4::gdk::Key::Return || key == gtk4::gdk::Key::KP_Enter {
                if modifier.contains(gtk4::gdk::ModifierType::SHIFT_MASK) {
                    return gtk4::glib::Propagation::Proceed;
                }
                let is_generating = state_kc.lock().map(|s| s.is_generating).unwrap_or(false);
                if !is_generating {
                    action_btn_kc.emit_clicked();
                }
                return gtk4::glib::Propagation::Stop;
            }
            gtk4::glib::Propagation::Proceed
        });
    }
    ctx.text_view.add_controller(key_controller);
}

