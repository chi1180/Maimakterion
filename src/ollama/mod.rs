//! Ollama HTTP/NDJSON client.
//!
//! All requests share one Tokio runtime and one `reqwest::Client` so
//! connection pooling and cancellation work across calls instead of creating a
//! fresh thread/runtime/client pair per request.

use crate::app::UiEvent;
use crate::attachments::request_images;
use crate::metrics::ResponseMetrics;
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

/// Timeout for small metadata requests (`/api/tags`, `/api/show`).
const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);
/// TCP/TLS connection timeout for every client request.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
/// Maximum time a chat stream may stay silent before we treat it as stalled.
const STREAM_IDLE_TIMEOUT: Duration = Duration::from_secs(120);
/// How often a waiting stream checks the cancel flag.
const CANCEL_POLL_INTERVAL: Duration = Duration::from_millis(200);

#[derive(Debug, Serialize)]
struct ChatRequest<'a> {
    model: String,
    messages: Vec<ChatMessageReq<'a>>,
    stream: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    think: Option<bool>,
    options: ChatOptions,
}

#[derive(Debug, Serialize)]
struct ChatMessageReq<'a> {
    role: &'a str,
    content: String,
    /// Base64 image bytes; omitted for text-only messages.
    #[serde(skip_serializing_if = "Option::is_none")]
    images: Option<Vec<String>>,
}

#[derive(Debug, Serialize)]
struct ChatOptions {
    num_ctx: u32,
}

#[derive(Debug, Deserialize)]
struct TagsResponse {
    models: Option<Vec<TagModel>>,
}

#[derive(Debug, Deserialize)]
struct TagModel {
    name: String,
}

#[derive(Debug, Deserialize)]
pub(crate) struct ChatStreamChunk {
    message: Option<ChatMessageResp>,
    done: Option<bool>,
    prompt_eval_count: Option<u64>,
    eval_count: Option<u64>,
    total_duration: Option<u64>,
    load_duration: Option<u64>,
    prompt_eval_duration: Option<u64>,
    eval_duration: Option<u64>,
    error: Option<String>,
}

impl ChatStreamChunk {
    #[cfg(test)]
    pub(crate) fn total_tokens(&self) -> Option<u64> {
        match (self.prompt_eval_count, self.eval_count) {
            (Some(input), Some(output)) => Some(input + output),
            _ => None,
        }
    }
}

#[derive(Debug, Deserialize)]
struct ChatMessageResp {
    content: Option<String>,
    thinking: Option<String>,
}

#[derive(Debug, Serialize)]
struct ShowRequest<'a> {
    model: &'a str,
}

#[derive(Debug, Deserialize)]
struct ShowResponse {
    capabilities: Option<Vec<String>>,
}

fn runtime() -> Result<&'static tokio::runtime::Runtime, String> {
    static RUNTIME: OnceLock<Result<tokio::runtime::Runtime, String>> = OnceLock::new();
    RUNTIME
        .get_or_init(|| tokio::runtime::Runtime::new().map_err(|error| error.to_string()))
        .as_ref()
        .map_err(|error| error.clone())
}

fn client() -> &'static reqwest::Client {
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    CLIENT.get_or_init(|| {
        reqwest::Client::builder()
            .connect_timeout(CONNECT_TIMEOUT)
            .build()
            .unwrap_or_else(|_| reqwest::Client::new())
    })
}

fn error_detail(body: &str) -> String {
    let body = body.trim();
    if body.is_empty() {
        return String::new();
    }
    let mut chars = body.chars();
    let preview: String = chars.by_ref().take(300).collect();
    if chars.next().is_some() {
        format!("{preview}…")
    } else {
        preview
    }
}

/// Fetch `/api/show` capabilities for a model. Failure simply means the Think
/// toggle stays disabled; it is not worth an error banner.

mod chat;
mod requests;
#[cfg(test)]
mod tests;

pub(crate) use chat::*;
pub(crate) use requests::*;
