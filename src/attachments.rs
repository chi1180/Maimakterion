//! Attachment handling: pending files, previews and inlined text attachments.

use crate::renderer;
use crate::store;
use gtk4::gio::prelude::*;
use gtk4::prelude::*;
use gtk4::subclass::prelude::ObjectSubclassIsExt;
use libadwaita as adw;
use libadwaita::prelude::*;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

pub(crate) const MAX_ATTACHMENTS: usize = 12;
const MAX_TEXT_ATTACHMENT: usize = 1024 * 1024;
const MAX_IMAGE_ATTACHMENT: usize = 16 * 1024 * 1024;

#[derive(Clone)]
pub(crate) enum PendingKind {
    Image {
        bytes: Vec<u8>,
        texture: gtk4::gdk::Texture,
        extension: String,
    },
    Text(String),
}

#[derive(Clone)]
pub(crate) struct PendingAttachment {
    pub(crate) id: String,
    pub(crate) display_name: String,
    pub(crate) kind: PendingKind,
}

impl PendingAttachment {
    pub(crate) fn image(
        display_name: String,
        bytes: Vec<u8>,
        texture: gtk4::gdk::Texture,
        extension: String,
    ) -> Self {
        Self {
            id: gtk4::glib::uuid_string_random().to_string(),
            display_name,
            kind: PendingKind::Image {
                bytes,
                texture,
                extension,
            },
        }
    }

    pub(crate) fn text(display_name: String, content: String) -> Self {
        Self {
            id: gtk4::glib::uuid_string_random().to_string(),
            display_name,
            kind: PendingKind::Text(content),
        }
    }
}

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

/// URL used by the WebView to fetch a stored attachment. The name is validated
/// by `store::attachment_path`, which also rejects traversal.
pub(crate) fn attachment_url(conversation_id: &str, name: &str) -> Option<String> {
    store::attachment_path(conversation_id, name)?;
    Some(format!("app://bundle/attachment/{conversation_id}/{name}"))
}

/// Base64-encode the images of one stored message for Ollama. Missing files are
/// skipped instead of failing the whole request.
pub(crate) fn request_images(conversation_id: &str, names: &[String]) -> Option<Vec<String>> {
    if names.is_empty() {
        return None;
    }
    let images: Vec<String> = names
        .iter()
        .filter_map(|name| {
            let path = store::attachment_path(conversation_id, name)?;
            let bytes = std::fs::read(path).ok()?;
            Some(gtk4::glib::base64_encode(&bytes).to_string())
        })
        .collect();
    if images.is_empty() {
        None
    } else {
        Some(images)
    }
}

/// Fence a file body with a marker that cannot collide with its contents.
pub(crate) fn fenced_block(text: &str) -> String {
    let fence = if text.contains("```") { "~~~~" } else { "```" };
    format!("{fence}\n{text}\n{fence}")
}

/// The bodies of the text attachments inlined into a stored user message,
/// in order, as `(display name, body)` pairs. This mirrors the format
/// written at send time (`Attached file: <name>` followed by a fenced
/// block), which is the only place a text attachment's body is kept.
pub(crate) fn attached_file_bodies(content: &str) -> Vec<(String, String)> {
    const HEADER: &str = "Attached file: ";
    let mut blocks = Vec::new();
    let mut rest = content;
    while let Some(start) = rest.find(HEADER) {
        let after_header = &rest[start + HEADER.len()..];
        let Some(name_end) = after_header.find("\n\n") else {
            break;
        };
        let name = &after_header[..name_end];
        let fenced = &after_header[name_end + 2..];
        let Some(fence_end) = fenced.find('\n') else {
            break;
        };
        let fence = &fenced[..fence_end];
        if fence != "```" && fence != "~~~~" {
            // Not a block we wrote (e.g. the user's own words); keep
            // scanning after this mention.
            rest = after_header;
            continue;
        }
        let body_and_rest = &fenced[fence_end + 1..];
        let closing = format!("\n{fence}");
        let Some(end) = body_and_rest.find(&closing) else {
            break;
        };
        blocks.push((name.to_string(), body_and_rest[..end].to_string()));
        rest = &body_and_rest[end + closing.len()..];
    }
    blocks
}

/// The `position`-th inlined text attachment of a stored user message.
pub(crate) fn attached_file_at(content: &str, position: usize) -> Option<(String, String)> {
    attached_file_bodies(content).into_iter().nth(position)
}

/// Build a pending attachment from a local file. Images are kept as their
/// original bytes when GDK can decode them; everything else must be small UTF-8
/// text.
pub(crate) fn pending_from_file(file: &gtk4::gio::File) -> Result<PendingAttachment, String> {
    let path = file
        .path()
        .ok_or_else(|| "Only local files can be attached.".to_string())?;
    let display_name = file
        .basename()
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_else(|| "Attachment".to_string());
    let extension = path
        .extension()
        .map(|extension| extension.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    let known_image = matches!(
        extension.as_str(),
        "png" | "jpg" | "jpeg" | "webp" | "gif" | "avif"
    );

    let metadata = std::fs::metadata(&path)
        .map_err(|error| format!("Could not read {display_name}: {error}"))?;
    let limit = if known_image {
        MAX_IMAGE_ATTACHMENT
    } else {
        MAX_TEXT_ATTACHMENT
    };
    if metadata.len() > limit as u64 {
        return Err(if known_image {
            format!("{display_name} is larger than 16 MiB.")
        } else {
            format!("{display_name} is larger than 1 MiB.")
        });
    }
    let bytes =
        std::fs::read(&path).map_err(|error| format!("Could not read {display_name}: {error}"))?;

    if known_image {
        match gtk4::gdk::Texture::from_filename(&path) {
            Ok(texture) => {
                return Ok(PendingAttachment::image(
                    display_name,
                    bytes,
                    texture,
                    extension,
                ));
            }
            Err(_) => return Err(format!("{display_name} could not be decoded as an image.")),
        }
    }

    // Unknown extension that GDK still decodes (e.g. BMP): re-encode as PNG.
    if let Ok(texture) = gtk4::gdk::Texture::from_filename(&path) {
        let png = texture.save_to_png_bytes().as_ref().to_vec();
        return Ok(PendingAttachment::image(
            display_name,
            png,
            texture,
            "png".to_string(),
        ));
    }

    let text =
        String::from_utf8(bytes).map_err(|_| format!("{display_name} is not valid UTF-8 text."))?;
    Ok(PendingAttachment::text(display_name, text))
}

pub(crate) fn show_attachment_error(window: &adw::ApplicationWindow, message: &str) {
    let alert = adw::AlertDialog::new(Some("Attachment"), Some(message));
    alert.add_response("ok", "OK");
    alert.set_close_response("ok");
    alert.present(Some(window));
}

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

/// An image widget zoomable over its full range: it draws its texture at
/// `zoom` × intrinsic size (centered), so wrapping it in a scroller gives
/// scroll-to-pan for free. A plain `gtk4::Picture` cannot do the zoom-out
/// half of that range.
mod zoomable_image {
    mod imp {
        // The glib macros expand to `glib::` paths; bring the re-export
        // into scope instead of depending on the glib crate directly.
        use gtk4::glib;
        use gtk4::prelude::*;
        use gtk4::subclass::prelude::*;
        use std::cell::{Cell, RefCell};

        #[derive(Default)]
        pub struct ZoomableImage {
            pub texture: RefCell<Option<gtk4::gdk::Texture>>,
            pub zoom: Cell<f64>,
        }

        #[gtk4::glib::object_subclass]
        impl ObjectSubclass for ZoomableImage {
            const NAME: &'static str = "MaimakterionZoomableImage";
            type Type = super::ZoomableImage;
            type ParentType = gtk4::DrawingArea;
            type Interfaces = (gtk4::Accessible, gtk4::Buildable);
        }

        impl ObjectImpl for ZoomableImage {}

        impl WidgetImpl for ZoomableImage {
            fn snapshot(&self, snapshot: &gtk4::Snapshot) {
                let Some(texture) = self.texture.borrow().clone() else {
                    return;
                };
                let scale = self.zoom.get();
                let w = (texture.width().max(1) as f64 * scale).round().max(1.0) as f32;
                let h = (texture.height().max(1) as f64 * scale).round().max(1.0) as f32;
                let obj = self.obj();
                let x = ((obj.width() as f32 - w) / 2.0).max(0.0);
                let y = ((obj.height() as f32 - h) / 2.0).max(0.0);
                snapshot.append_texture(&texture, &gtk4::graphene::Rect::new(x, y, w, h));
            }
        }

        impl DrawingAreaImpl for ZoomableImage {}

        impl AccessibleImpl for ZoomableImage {}

        impl BuildableImpl for ZoomableImage {}
    }

    gtk4::glib::wrapper! {
        pub struct ZoomableImage(ObjectSubclass<imp::ZoomableImage>)
            @extends gtk4::DrawingArea, gtk4::Widget,
            @implements gtk4::Accessible, gtk4::Buildable, gtk4::ConstraintTarget;
    }
}

impl zoomable_image::ZoomableImage {
    fn new(texture: &gtk4::gdk::Texture) -> Self {
        let image: Self = gtk4::glib::Object::builder().build();
        *image.imp().texture.borrow_mut() = Some(texture.clone());
        image.set_zoom(1.0);
        image
    }

    fn zoom(&self) -> f64 {
        self.imp().zoom.get()
    }

    fn set_zoom(&self, zoom: f64) {
        let zoom = zoom.clamp(0.01, 32.0);
        self.imp().zoom.set(zoom);
        let texture = self.imp().texture.borrow();
        if let Some(texture) = texture.as_ref() {
            self.set_size_request(
                (texture.width().max(1) as f64 * zoom).round().max(1.0) as i32,
                (texture.height().max(1) as f64 * zoom).round().max(1.0) as i32,
            );
        }
        self.queue_draw();
    }
}

pub(crate) fn show_image_preview(window: &adw::ApplicationWindow, path: &std::path::Path) {
    use zoomable_image::ZoomableImage as ZoomableImageWidget;

    let texture = match gtk4::gdk::Texture::from_filename(path) {
        Ok(texture) => texture,
        Err(error) => {
            show_attachment_error(window, &format!("This image could not be opened: {error}"));
            return;
        }
    };
    let intrinsic_w = texture.width().max(1);
    let intrinsic_h = texture.height().max(1);

    let image = ZoomableImageWidget::new(&texture);
    image.set_halign(gtk4::Align::Center);
    image.set_valign(gtk4::Align::Center);

    let scroller = gtk4::ScrolledWindow::new();
    scroller.set_policy(gtk4::PolicyType::Automatic, gtk4::PolicyType::Automatic);
    scroller.set_child(Some(&image));

    let zoom_label = gtk4::Label::new(Some("100%"));
    zoom_label.set_width_chars(5);
    zoom_label.set_justify(gtk4::Justification::Center);

    let apply_zoom = {
        let image = image.clone();
        let zoom_label = zoom_label.clone();
        Rc::new(move |next: f64| {
            image.set_zoom(next);
            zoom_label.set_text(&format!("{}%", (image.zoom() * 100.0).round() as i64));
        })
    };

    let fit_zoom = {
        let scroller = scroller.clone();
        let apply_zoom = apply_zoom.clone();
        move || {
            let (viewport_w, viewport_h) = (scroller.width(), scroller.height());
            if viewport_w > 0 && viewport_h > 0 {
                apply_zoom(
                    (viewport_w as f64 / intrinsic_w as f64)
                        .min(viewport_h as f64 / intrinsic_h as f64),
                );
            }
        }
    };

    // First map: the scroller has its real allocation, so fit to it rather
    // than guessing from the requested dialog size (which the window may
    // have capped).
    {
        let fit_zoom = fit_zoom.clone();
        let image_for_map = image.clone();
        let fitted = std::cell::Cell::new(false);
        image.connect_map(move |_| {
            if !fitted.get() {
                let before = image_for_map.zoom();
                fit_zoom();
                if image_for_map.zoom() != before {
                    fitted.set(true);
                }
            }
        });
    }

    let zoom_out = gtk4::Button::from_icon_name("zoom-out-symbolic");
    zoom_out.set_tooltip_text(Some("Zoom out"));
    {
        let apply_zoom = apply_zoom.clone();
        let image = image.clone();
        zoom_out.connect_clicked(move |_| apply_zoom(image.zoom() / 1.25));
    }
    let zoom_in = gtk4::Button::from_icon_name("zoom-in-symbolic");
    zoom_in.set_tooltip_text(Some("Zoom in"));
    {
        let apply_zoom = apply_zoom.clone();
        let image = image.clone();
        zoom_in.connect_clicked(move |_| apply_zoom(image.zoom() * 1.25));
    }
    let fit_button = gtk4::Button::with_label("Fit");
    fit_button.set_tooltip_text(Some("Fit to window"));
    fit_button.connect_clicked(move |_| fit_zoom());

    let controls = gtk4::Box::new(gtk4::Orientation::Horizontal, 4);
    controls.append(&zoom_out);
    controls.append(&zoom_label);
    controls.append(&zoom_in);
    controls.append(&fit_button);

    preview_dialog(
        window,
        "Attached image",
        scroller.upcast_ref(),
        Some(controls.upcast_ref()),
    );
}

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn attached_file_bodies_recovers_inlined_files_in_order() {
        let content = "look at these\n\n\
            Attached file: notes.txt\n\n```\nfirst body\n```\n\n\
            Attached file: code.md\n\n~~~~\n# has ``` fences\n~~~~";

        assert_eq!(
            attached_file_bodies(content),
            vec![
                ("notes.txt".to_string(), "first body".to_string()),
                ("code.md".to_string(), "# has ``` fences".to_string()),
            ]
        );
        assert_eq!(
            attached_file_at(content, 1),
            Some(("code.md".to_string(), "# has ``` fences".to_string()))
        );
        assert_eq!(attached_file_at(content, 2), None);
    }

    #[test]
    fn attached_file_bodies_ignores_plain_mentions() {
        let content = "the Attached file: readme is not a block\n\nno attachments here";
        assert!(attached_file_bodies(content).is_empty());
        assert!(attached_file_bodies("just a prompt").is_empty());
    }
}
