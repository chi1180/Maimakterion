use super::*;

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
