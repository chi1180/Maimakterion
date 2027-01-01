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


mod persistence;
pub use persistence::*;
#[cfg(test)]
mod tests;
