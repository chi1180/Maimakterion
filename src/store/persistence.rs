use super::*;

pub(super) fn now_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(0)
}

pub fn directory() -> PathBuf {
    gtk4::glib::user_data_dir()
        .join("maimakterion")
        .join("conversations")
}

pub fn load_all() -> Vec<Conversation> {
    load_all_in(&directory())
}

/// Reads one conversation by id from a store directory. Used by the search
/// indexer, which walks the store from its own thread without holding every
/// conversation in memory.
pub fn load_one_in(dir: &Path, id: &str) -> Option<Conversation> {
    if !safe_id(id) {
        return None;
    }
    let bytes = fs::read(dir.join(format!("{id}.json"))).ok()?;
    match serde_json::from_slice::<Conversation>(&bytes) {
        Ok(conversation) if safe_id(&conversation.id) => Some(conversation),
        _ => None,
    }
}

pub(super) fn load_all_in(dir: &Path) -> Vec<Conversation> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut conversations = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|extension| extension.to_str()) != Some("json") {
            continue;
        }
        let Ok(bytes) = fs::read(&path) else {
            continue;
        };
        match serde_json::from_slice::<Conversation>(&bytes) {
            Ok(conversation) if safe_id(&conversation.id) => conversations.push(conversation),
            Ok(_) => eprintln!("store: ignoring {} with an unsafe id", path.display()),
            Err(error) => eprintln!("store: skipping {}: {error}", path.display()),
        }
    }
    conversations.sort_by(|a, b| {
        b.pinned
            .cmp(&a.pinned)
            .then_with(|| b.updated_at.cmp(&a.updated_at))
    });
    conversations
}

pub fn save(conversation: &Conversation) -> std::io::Result<()> {
    save_in(&directory(), conversation)
}

pub(super) fn save_in(dir: &Path, conversation: &Conversation) -> std::io::Result<()> {
    fs::create_dir_all(dir)?;
    let path = dir.join(format!("{}.json", conversation.id));
    let temp = dir.join(format!("{}.json.tmp", conversation.id));
    let bytes = serde_json::to_vec_pretty(conversation).map_err(std::io::Error::other)?;
    fs::write(&temp, bytes)?;
    fs::rename(&temp, &path)?;
    Ok(())
}

pub fn delete(id: &str) {
    if !safe_id(id) {
        return;
    }
    let _ = fs::remove_file(directory().join(format!("{id}.json")));
    let _ = fs::remove_dir_all(attachments_dir(id));
}

/// Attachment files live next to the conversation JSON, one directory per
/// conversation, so deleting a conversation is a single recursive removal.
pub fn attachments_dir(id: &str) -> PathBuf {
    directory().join("attachments").join(id)
}

pub fn attachment_path(id: &str, name: &str) -> Option<PathBuf> {
    if !safe_id(id) || !safe_file_name(name) {
        return None;
    }
    Some(attachments_dir(id).join(name))
}

pub fn save_attachment(id: &str, name: &str, bytes: &[u8]) -> std::io::Result<()> {
    let path =
        attachment_path(id, name).ok_or_else(|| std::io::Error::other("unsafe attachment name"))?;
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    fs::write(path, bytes)
}

/// MIME type used by the `app://` route. Only formats the renderer needs.
pub fn attachment_mime(name: &str) -> &'static str {
    match name
        .rsplit_once('.')
        .map(|(_, extension)| extension.to_ascii_lowercase())
        .as_deref()
    {
        Some("png") => "image/png",
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("webp") => "image/webp",
        Some("gif") => "image/gif",
        Some("avif") => "image/avif",
        _ => "application/octet-stream",
    }
}

fn safe_file_name(name: &str) -> bool {
    !name.is_empty()
        && name != "."
        && name != ".."
        && name.chars().all(|character| {
            character.is_ascii_alphanumeric() || matches!(character, '-' | '_' | '.')
        })
}

fn safe_id(id: &str) -> bool {
    !id.is_empty()
        && id
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || character == '-')
}

