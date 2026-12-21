//! Conversation model and on-disk storage.
//!
//! Each conversation is a JSON file under
//! `$XDG_DATA_HOME/maimakterion/conversations/`. Thinking text is deliberately
//! not stored: it is not part of the request history.

use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// Token counts and timings Ollama reported for one answer, stored so the
/// performance section still works after the app restarts. Durations are in
/// nanoseconds as reported by Ollama unless the name says `secs`.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct StoredMetrics {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt_eval_count: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub eval_count: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total_duration: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub load_duration: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt_eval_duration: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub eval_duration: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first_any_token_secs: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first_content_token_secs: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total_elapsed_secs: Option<f64>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct StoredMessage {
    pub role: String,
    pub content: String,
    /// What the user actually typed. `content` may also carry the bodies of
    /// inlined text attachments; the log shows this field instead.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display: Option<String>,
    /// Display names of the text files whose bodies are inlined in `content`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<String>,
    /// Generated file names inside this conversation's attachment directory.
    #[serde(default)]
    pub images: Vec<String>,
    /// Original display names of the attached images, parallel to `images`.
    /// Older conversations may not have them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub image_names: Vec<String>,
    /// Measured performance for an assistant answer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub metrics: Option<StoredMetrics>,
}

impl StoredMessage {
    pub fn new(role: &str, content: impl Into<String>, images: Vec<String>) -> Self {
        Self {
            role: role.to_string(),
            content: content.into(),
            display: None,
            files: Vec::new(),
            images,
            image_names: Vec::new(),
            metrics: None,
        }
    }

    /// Records the original display names shown in the composer tray.
    pub fn with_image_names(mut self, names: Vec<String>) -> Self {
        self.image_names = names;
        self
    }

    /// Attaches the measured performance of an assistant answer.
    pub fn with_metrics(mut self, metrics: StoredMetrics) -> Self {
        self.metrics = Some(metrics);
        self
    }

    /// Records the user-visible prompt text and the names of the text files
    /// that were inlined into `content` for the model.
    pub fn with_attachments(mut self, display: impl Into<String>, files: Vec<String>) -> Self {
        self.display = Some(display.into());
        self.files = files;
        self
    }

    /// Prompt text without the inlined file bodies, for the message log.
    pub fn shown_text(&self) -> &str {
        self.display.as_deref().unwrap_or(&self.content)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Conversation {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default = "default_think")]
    pub think: bool,
    #[serde(default)]
    pub pinned: bool,
    /// Set when an answer finishes while another conversation is open.
    #[serde(default)]
    pub unread: bool,
    #[serde(default)]
    pub updated_at: u64,
    #[serde(default)]
    pub messages: Vec<StoredMessage>,
}

fn default_think() -> bool {
    true
}

impl Conversation {
    pub fn new(model: Option<String>) -> Self {
        Self {
            id: gtk4::glib::uuid_string_random().to_string(),
            title: String::new(),
            model,
            think: true,
            pinned: false,
            unread: false,
            updated_at: now_millis(),
            messages: Vec::new(),
        }
    }

    /// Newest activity first, with pinned conversations kept at the top.
    pub fn sort(items: &mut [Conversation]) {
        items.sort_by(|a, b| {
            b.pinned
                .cmp(&a.pinned)
                .then_with(|| b.updated_at.cmp(&a.updated_at))
        });
    }

    pub fn push(&mut self, role: &str, content: String) {
        self.push_message(StoredMessage::new(role, content, Vec::new()));
    }

    pub fn push_message(&mut self, message: StoredMessage) {
        self.messages.push(message);
        self.touch();
    }

    pub fn touch(&mut self) {
        self.updated_at = now_millis();
    }

    /// Derive a stable title from the first user message. The app never asks
    /// the model to invent one.
    pub fn set_title_from(&mut self, text: &str) {
        if !self.title.is_empty() {
            return;
        }
        let first_line = text.lines().next().unwrap_or("").trim();
        let mut title = String::new();
        for character in first_line.chars().take(60) {
            title.push(character);
        }
        if first_line.chars().count() > 60 {
            title.push('…');
        }
        self.title = if title.is_empty() {
            "New conversation".to_string()
        } else {
            title
        };
    }

    /// Plain Markdown export of the whole conversation. Attachment file names
    /// are written as relative links inside the conversation folder.
    pub fn to_markdown(&self) -> String {
        let mut out = String::new();
        let title = if self.title.is_empty() {
            "Conversation"
        } else {
            self.title.as_str()
        };
        out.push_str(&format!("# {title}\n\n"));
        if let Some(model) = &self.model {
            out.push_str(&format!("_Model: {model}_\n\n"));
        }
        for message in &self.messages {
            match message.role.as_str() {
                "user" => out.push_str("## User\n\n"),
                "assistant" => out.push_str("## Assistant\n\n"),
                _ => continue,
            }
            for name in &message.images {
                out.push_str(&format!("![Attached image](attachments/{name})\n\n"));
            }
            out.push_str(message.content.trim_end());
            out.push_str("\n\n");
        }
        out
    }
}

fn now_millis() -> u64 {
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

fn load_all_in(dir: &Path) -> Vec<Conversation> {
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

fn save_in(dir: &Path, conversation: &Conversation) -> std::io::Result<()> {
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

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let unique = format!(
            "maimakterion-test-{}-{}-{}",
            std::process::id(),
            now_millis(),
            name
        );
        let dir = std::env::temp_dir().join(unique);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn saves_loads_orders_and_deletes() {
        let dir = temp_dir("roundtrip");

        let mut first = Conversation::new(Some("model-a".to_string()));
        first.id = "first".to_string();
        first.set_title_from("First conversation");
        first.push("user", "hello".to_string());
        first.updated_at = 10;

        let mut second = Conversation::new(None);
        second.id = "second".to_string();
        second.set_title_from("Second conversation");
        second.push("assistant", "hi".to_string());
        second.updated_at = 20;

        save_in(&dir, &first).unwrap();
        save_in(&dir, &second).unwrap();

        let loaded = load_all_in(&dir);
        assert_eq!(loaded.len(), 2);
        assert_eq!(loaded[0].id, "second");
        assert_eq!(loaded[1].id, "first");
        assert_eq!(loaded[1].model.as_deref(), Some("model-a"));
        assert_eq!(loaded[1].messages[0].content, "hello");

        fs::remove_file(dir.join("second.json")).unwrap();
        let loaded = load_all_in(&dir);
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].id, "first");

        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn skips_unsafe_ids() {
        let dir = temp_dir("unsafe");
        let mut conversation = Conversation::new(None);
        conversation.id = "../escape".to_string();
        let bytes = serde_json::to_vec(&conversation).unwrap();
        fs::write(dir.join("bad.json"), bytes).unwrap();

        assert!(load_all_in(&dir).is_empty());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn title_is_derived_from_the_first_line() {
        let mut conversation = Conversation::new(None);
        conversation.set_title_from("  First line\nsecond line");
        assert_eq!(conversation.title, "First line");

        let long = "x".repeat(100);
        let mut conversation = Conversation::new(None);
        conversation.set_title_from(&long);
        assert_eq!(conversation.title.chars().count(), 61);
        assert!(conversation.title.ends_with('…'));
    }

    #[test]
    fn attachment_paths_reject_traversal() {
        assert!(attachment_path("conversation", "image.png").is_some());
        assert!(attachment_path("conversation", "../escape.png").is_none());
        assert!(attachment_path("conversation", "a/b.png").is_none());
        assert!(attachment_path("../conversation", "image.png").is_none());
        assert!(attachment_path("conversation", "").is_none());
        assert_eq!(attachment_mime("photo.PNG"), "image/png");
        assert_eq!(attachment_mime("notes.txt"), "application/octet-stream");
    }

    #[test]
    fn messages_default_to_no_images() {
        let message: StoredMessage =
            serde_json::from_str(r#"{"role":"user","content":"hi"}"#).unwrap();
        assert!(message.images.is_empty());

        let message: StoredMessage =
            serde_json::from_str(r#"{"role":"user","content":"hi","images":["a.png"]}"#).unwrap();
        assert_eq!(message.images, vec!["a.png".to_string()]);
    }

    #[test]
    fn shown_text_hides_inlined_files() {
        let message = StoredMessage::new("user", "just a prompt", Vec::new());
        assert_eq!(message.shown_text(), "just a prompt");

        let message = StoredMessage::new(
            "user",
            "look\n\nAttached file: notes.txt\n\n```\nsecret\n```",
            Vec::new(),
        )
        .with_attachments("look", vec!["notes.txt".to_string()]);
        assert_eq!(message.shown_text(), "look");
        assert_eq!(message.files, vec!["notes.txt".to_string()]);
    }

    #[test]
    fn metrics_survive_a_round_trip() {
        let mut conversation = Conversation::new(None);
        conversation.push_message(
            StoredMessage::new("assistant", "hi", Vec::new()).with_metrics(StoredMetrics {
                prompt_eval_count: Some(10),
                eval_count: Some(4),
                eval_duration: Some(2_000_000_000),
                first_content_token_secs: Some(0.25),
                ..Default::default()
            }),
        );
        let bytes = serde_json::to_vec(&conversation).unwrap();
        let back: Conversation = serde_json::from_slice(&bytes).unwrap();
        let metrics = back.messages[0].metrics.as_ref().unwrap();
        assert_eq!(metrics.prompt_eval_count, Some(10));
        assert_eq!(metrics.eval_count, Some(4));
        assert_eq!(metrics.eval_duration, Some(2_000_000_000));
        assert_eq!(metrics.first_content_token_secs, Some(0.25));
    }

    #[test]
    fn pinned_conversations_sort_first() {
        let mut older = Conversation::new(None);
        older.id = "older".to_string();
        older.updated_at = 10;

        let mut newer = Conversation::new(None);
        newer.id = "newer".to_string();
        newer.updated_at = 20;

        let mut pinned = Conversation::new(None);
        pinned.id = "pinned".to_string();
        pinned.updated_at = 1;
        pinned.pinned = true;

        let mut items = vec![older, newer, pinned];
        Conversation::sort(&mut items);
        let ids: Vec<&str> = items.iter().map(|item| item.id.as_str()).collect();
        assert_eq!(ids, vec!["pinned", "newer", "older"]);
    }

    #[test]
    fn markdown_export_includes_roles_and_images() {
        let mut conversation = Conversation::new(Some("model-a".to_string()));
        conversation.title = "Hello".to_string();
        conversation.push("user", "Hi there".to_string());
        conversation.messages[0]
            .images
            .push("photo.png".to_string());
        conversation.push("assistant", "Hello!".to_string());

        let markdown = conversation.to_markdown();
        assert!(markdown.starts_with("# Hello\n"));
        assert!(markdown.contains("_Model: model-a_"));
        assert!(markdown.contains("## User"));
        assert!(markdown.contains("![Attached image](attachments/photo.png)"));
        assert!(markdown.contains("## Assistant"));
        assert!(markdown.contains("Hello!"));
    }
}
