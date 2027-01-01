//! Application settings persisted as JSON under
//! `$XDG_CONFIG_HOME/maimakterion/settings.json`.
//!
//! Only the options the app actually applies are stored. Malformed files and
//! invalid values fall back to defaults rather than failing startup.

use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

pub const DEFAULT_OLLAMA_URL: &str = "http://127.0.0.1:11434";
pub const DEFAULT_NUM_CTX: u32 = 4096;
pub const MIN_NUM_CTX: u32 = 512;
pub const MAX_NUM_CTX: u32 = 131072;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Settings {
    #[serde(default = "default_url")]
    pub ollama_url: String,
    #[serde(default)]
    pub default_model: Option<String>,
    #[serde(default = "default_num_ctx")]
    pub num_ctx: u32,
    /// Show the generation time under each answer.
    #[serde(default = "default_true")]
    pub show_generation_time: bool,
    /// Show the time to first token under each answer.
    #[serde(default = "default_true")]
    pub show_first_token_time: bool,
    /// Show the generation speed under each answer.
    #[serde(default = "default_true")]
    pub show_generation_speed: bool,
    /// Index conversations for semantic search and allow opening the search
    /// dialog. Existing settings without this field keep search enabled.
    #[serde(default = "default_true")]
    pub search_enabled: bool,
}

fn default_true() -> bool {
    true
}

fn default_url() -> String {
    DEFAULT_OLLAMA_URL.to_string()
}

fn default_num_ctx() -> u32 {
    DEFAULT_NUM_CTX
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            ollama_url: default_url(),
            default_model: None,
            num_ctx: default_num_ctx(),
            show_generation_time: true,
            show_first_token_time: true,
            show_generation_speed: true,
            search_enabled: true,
        }
    }
}

impl Settings {
    /// Accept what the user typed in the URL row: trim whitespace and any
    /// trailing slash. Returns `None` when the value cannot be an HTTP(S) URL.
    pub fn clean_url(value: &str) -> Option<String> {
        let url = value.trim().trim_end_matches('/').to_string();
        if url.starts_with("http://") || url.starts_with("https://") {
            Some(url)
        } else {
            None
        }
    }
}

pub fn directory() -> PathBuf {
    gtk4::glib::user_config_dir().join("maimakterion")
}

pub fn path() -> PathBuf {
    directory().join("settings.json")
}

pub fn load() -> Settings {
    validate(load_from(&path()))
}

fn load_from(path: &Path) -> Settings {
    let Ok(bytes) = fs::read(path) else {
        return Settings::default();
    };
    serde_json::from_slice(&bytes).unwrap_or_else(|error| {
        eprintln!("settings: ignoring {}: {error}", path.display());
        Settings::default()
    })
}

/// Keep values usable even if the file was edited by hand.
fn validate(mut settings: Settings) -> Settings {
    settings.ollama_url =
        Settings::clean_url(&settings.ollama_url).unwrap_or_else(|| DEFAULT_OLLAMA_URL.to_string());
    if settings.num_ctx < MIN_NUM_CTX {
        settings.num_ctx = DEFAULT_NUM_CTX;
    }
    if settings.num_ctx > MAX_NUM_CTX {
        settings.num_ctx = MAX_NUM_CTX;
    }
    if settings
        .default_model
        .as_deref()
        .map(str::trim)
        .map(str::is_empty)
        .unwrap_or(false)
    {
        settings.default_model = None;
    }
    settings
}

pub fn save(settings: &Settings) -> std::io::Result<()> {
    save_to(&path(), settings)
}

fn save_to(path: &Path, settings: &Settings) -> std::io::Result<()> {
    let Some(dir) = path.parent() else {
        return Err(std::io::Error::other("settings path has no parent"));
    };
    fs::create_dir_all(dir)?;
    let temp = dir.join("settings.json.tmp");
    let bytes = serde_json::to_vec_pretty(settings).map_err(std::io::Error::other)?;
    fs::write(&temp, bytes)?;
    fs::rename(&temp, path)?;
    Ok(())
}


#[cfg(test)]
mod tests;
