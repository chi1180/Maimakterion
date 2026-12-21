//! Composer action handlers.

use crate::app::AppState;
use crate::attachments::{
    PendingAttachment, PendingKind, add_pending, attachment_url, fenced_block, pending_from_file,
    pick_attachments, refresh_attachment_tray, show_attachment_error,
};
use crate::ollama::{request_capabilities, spawn_chat};
use crate::store;
use crate::ui::context::UiContext;
use crate::ui::details::{refresh_chat_details, set_think_chip};
use crate::ui::models::{model_names, selected_model};
use crate::ui::sidebar::refresh_sidebar;
use gtk4::prelude::*;
use std::sync::{Arc, Mutex};

pub(crate) const INPUT_HINT: &str = "Enter to send · Shift+Enter for newline";
const BUSY_ELSEWHERE_HINT: &str = "Another chat is generating — wait or switch back to stop it";

/// Keeps the composer consistent with who owns the active generation. While
/// another conversation is generating, the whole composer is disabled and
/// explains why instead of showing a stop button for a request the user is
/// not looking at.
#[allow(clippy::too_many_arguments)]
pub(crate) fn refresh_composer_state(
    state: &Arc<Mutex<AppState>>,
    current_id: &Arc<Mutex<Option<String>>>,
    text_view: &gtk4::TextView,
    add_menu_btn: &gtk4::MenuButton,
    model_dropdown: &gtk4::DropDown,
    cancel_btn: &gtk4::Button,
    action_btn: &gtk4::Button,
    hint_label: &gtk4::Label,
) {
    let current = current_id.lock().unwrap().clone();
    let (locked, generating_here) = {
        let s = state.lock().unwrap();
        let target = s.generating_id.as_deref();
        let generating_here = s.is_generating && target.is_some() && target == current.as_deref();
        let locked = s.is_generating && target.is_some() && target != current.as_deref();
        (locked, generating_here)
    };
    text_view.set_sensitive(!locked);
    add_menu_btn.set_sensitive(!locked);
    cancel_btn.set_sensitive(!locked);
    let has_models = !model_names(model_dropdown).is_empty();
    model_dropdown.set_sensitive(!locked && has_models);
    action_btn.set_sensitive(!locked);
    if locked {
        action_btn.set_icon_name("mail-send-symbolic");
        action_btn.set_tooltip_text(Some(BUSY_ELSEWHERE_HINT));
        hint_label.set_text(BUSY_ELSEWHERE_HINT);
    } else if generating_here {
        action_btn.set_icon_name("media-playback-stop-symbolic");
        action_btn.set_tooltip_text(Some("Stop generating"));
        hint_label.set_text(INPUT_HINT);
    } else {
        action_btn.set_icon_name("mail-send-symbolic");
        action_btn.set_tooltip_text(Some("Send message"));
        hint_label.set_text(INPUT_HINT);
    }
}

pub(crate) fn connect_send_button(ctx: &UiContext) {
    let state_action = ctx.state.clone();
    let tx_action = ctx.tx.clone();
    let text_view_action = ctx.text_view.clone();
    let chat_action = ctx.chat.clone();
    let model_dropdown_action = ctx.model_dropdown.clone();
    let action_btn_action = ctx.action_btn.clone();
    let cancel_btn_action = ctx.cancel_btn.clone();
    let add_menu_btn_action = ctx.add_menu_btn.clone();
    let hint_label_action = ctx.hint_label.clone();
    let conversations_send = ctx.conversations.clone();
    let current_id_send = ctx.current_id.clone();
    let sidebar_send = ctx.sidebar.clone();
    let meter_send = ctx.meter.clone();
    let pending_send = ctx.pending.clone();
    let tray_send = ctx.attachment_tray.clone();
    let scroller_send = ctx.attachment_scroller.clone();
    let details_send = ctx.details.clone();
    let indexer_send = ctx.indexer.clone();
    ctx.action_btn.connect_clicked(move |_| {
        // If generating, stop
        {
            let s = state_action.lock().unwrap();
            if s.is_generating {
                if let Ok(mut cf) = s.cancel_flag.lock() {
                    *cf = true;
                }
                return;
            }
        }
        // Send
        let buf = text_view_action.buffer();
        let start = buf.start_iter();
        let end = buf.end_iter();
        let text = buf.text(&start, &end, false).to_string();
        let text = text.trim().to_string();
        let pending_items = pending_send.lock().unwrap().clone();
        if text.is_empty() && pending_items.is_empty() {
            return;
        }
        let Some(model_name) = selected_model(&model_dropdown_action) else {
            return;
        };

        let has_images = pending_items
            .iter()
            .any(|attachment| matches!(attachment.kind, PendingKind::Image { .. }));
        let supports_vision = state_action
            .lock()
            .map(|state| state.supports_vision)
            .unwrap_or(false);
        if has_images && !supports_vision {
            chat_action.add_error(
                "This model does not accept images. Choose a vision model or remove the images.",
            );
            return;
        }

        // Text attachments are inlined into the prompt so they replay from the
        // stored message with no extra blob. The log shows only their names.
        let mut content = text.clone();
        let mut text_files = Vec::new();
        for attachment in &pending_items {
            if let PendingKind::Text(file_text) = &attachment.kind {
                text_files.push(attachment.display_name.clone());
                if !content.is_empty() {
                    content.push_str("\n\n");
                }
                content.push_str(&format!("Attached file: {}\n\n", attachment.display_name));
                content.push_str(&fenced_block(file_text));
            }
        }

        // Once the edited prompt is being sent, the held exchange is replaced
        // rather than restored, so drop the stash now.
        let edit_stash = state_action
            .lock()
            .ok()
            .and_then(|mut state| state.edit_stash.take());

        let think = state_action
            .lock()
            .map(|state| state.think)
            .unwrap_or(false);

        // The conversation must exist before images are written to its own
        // attachment directory.
        let (conversation_id, image_names, image_display_names) = {
            let mut items = conversations_send.lock().unwrap();
            let mut id_guard = current_id_send.lock().unwrap();
            let existing = id_guard
                .as_ref()
                .and_then(|id| items.iter().position(|conversation| conversation.id == *id));
            let index = match existing {
                Some(index) => index,
                None => {
                    let mut conversation = store::Conversation::new(Some(model_name.clone()));
                    conversation.think = think;
                    items.push(conversation);
                    let index = items.len() - 1;
                    *id_guard = Some(items[index].id.clone());
                    index
                }
            };
            let id = items[index].id.clone();

            let mut image_names = Vec::new();
            let mut image_display_names = Vec::new();
            for attachment in &pending_items {
                if let PendingKind::Image {
                    bytes, extension, ..
                } = &attachment.kind
                {
                    let name = format!("{}.{}", attachment.id, extension);
                    if store::save_attachment(&id, &name, bytes).is_ok() {
                        image_names.push(name);
                        image_display_names.push(attachment.display_name.clone());
                    }
                }
            }

            let conversation = &mut items[index];
            if let Some(stash) = edit_stash.as_ref() {
                if stash.conversation_id == id {
                    let keep = stash.start_index.min(conversation.messages.len());
                    conversation.messages.truncate(keep);
                }
            }
            if conversation.title.is_empty() {
                let title_source = if text.is_empty() {
                    pending_items
                        .first()
                        .map(|attachment| attachment.display_name.as_str())
                        .unwrap_or("Attachment")
                } else {
                    text.as_str()
                };
                conversation.set_title_from(title_source);
            }
            conversation.model = Some(model_name.clone());
            conversation.think = think;
            conversation.push_message(
                store::StoredMessage::new("user", content.clone(), image_names.clone())
                    .with_image_names(image_display_names.clone())
                    .with_attachments(text.clone(), text_files.clone()),
            );
            let _ = store::save(conversation);
            indexer_send.index(conversation.clone());
            (id, image_names, image_display_names)
        };

        let (request_id, history_snapshot, cancel_flag, ollama_url, num_ctx, think_option) = {
            let mut s = state_action.lock().unwrap();
            // Each request gets its own cancel flag; retire the previous one
            // and ignore its late events via the request id.
            if let Ok(mut cf) = s.cancel_flag.lock() {
                *cf = true;
            }
            s.cancel_flag = Arc::new(Mutex::new(false));
            s.is_generating = true;
            s.generating_id = Some(conversation_id.clone());
            s.current_assistant.clear();
            s.current_thinking.clear();
            s.edit_stash = None;
            s.active_request = s.active_request.wrapping_add(1);
            let request_id = s.active_request;
            s.messages.push(
                store::StoredMessage::new("user", content.clone(), image_names.clone())
                    .with_image_names(image_display_names)
                    .with_attachments(text.clone(), text_files.clone()),
            );
            let think_option = if s.supports_thinking && !s.think {
                Some(false)
            } else {
                None
            };
            (
                request_id,
                s.messages.clone(),
                s.cancel_flag.clone(),
                s.ollama_url.clone(),
                s.num_ctx,
                think_option,
            )
        };
        let (user_index, limit) = {
            let s = state_action.lock().unwrap();
            (s.messages.len().saturating_sub(1), s.num_ctx)
        };
        refresh_sidebar(&sidebar_send, &conversations_send, &current_id_send);
        meter_send.reset(limit);
        refresh_chat_details(
            &details_send,
            &state_action,
            &conversations_send,
            &current_id_send,
            &model_dropdown_action,
            &chat_action,
        );

        pending_send.lock().unwrap().clear();
        refresh_attachment_tray(&tray_send, &scroller_send, &pending_send);
        text_view_action.buffer().set_text("");
        let urls: Vec<String> = image_names
            .iter()
            .filter_map(|name| attachment_url(&conversation_id, name))
            .collect();
        cancel_btn_action.set_visible(false);
        chat_action.set_editing(false);
        chat_action.add_user_with_attachments(&text, &urls, &text_files, user_index);
        chat_action.begin_assistant(user_index + 1);
        refresh_composer_state(
            &state_action,
            &current_id_send,
            &text_view_action,
            &add_menu_btn_action,
            &model_dropdown_action,
            &cancel_btn_action,
            &action_btn_action,
            &hint_label_action,
        );

        spawn_chat(
            tx_action.clone(),
            model_name,
            Some(conversation_id),
            request_id,
            ollama_url,
            num_ctx,
            history_snapshot,
            cancel_flag,
            think_option,
        );
    });
}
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

pub(crate) fn wire_think_action(ctx: &UiContext) {
    {
        let state = ctx.state.clone();
        let chip = ctx.think_chip.clone();
        ctx.think_action.connect_change_state(move |action, value| {
            let active = value.and_then(|value| value.get::<bool>()).unwrap_or(false);
            action.set_state(&gtk4::glib::Variant::from(active));
            if let Ok(mut state) = state.lock() {
                state.think = active;
            }
            set_think_chip(&chip, active);
        });
    }
    ctx.window.add_action(&ctx.think_action);
    // Stay disabled until the selected model reports its capabilities.
    ctx.think_action.set_enabled(false);
    {
        let action = ctx.think_action.clone();
        ctx.think_chip.connect_clicked(move |_| {
            action.change_state(&gtk4::glib::Variant::from(false));
        });
    }
}

pub(crate) fn wire_model_capabilities(ctx: &UiContext) {
    // Ask Ollama which capabilities the selected model has whenever the
    // selection changes; the thinking action follows the answer.
    {
        let tx_caps = ctx.tx.clone();
        let state_caps = ctx.state.clone();
        let think_action_caps = ctx.think_action.clone();
        let think_chip_caps = ctx.think_chip.clone();
        ctx.model_dropdown.connect_selected_notify(move |dropdown| {
            if let Ok(mut state) = state_caps.lock() {
                state.supports_thinking = false;
                state.supports_vision = false;
            }
            think_action_caps.set_enabled(false);
            set_think_chip(&think_chip_caps, false);
            let Some(model) = selected_model(dropdown) else {
                return;
            };
            let url = {
                let state = state_caps.lock().unwrap();
                state.ollama_url.clone()
            };
            request_capabilities(tx_caps.clone(), url, model);
        });
    }
}
