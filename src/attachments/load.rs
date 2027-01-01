use super::*;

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
