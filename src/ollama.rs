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
pub(crate) fn request_capabilities(
    tx: async_channel::Sender<UiEvent>,
    ollama_url: String,
    model: String,
) {
    let Ok(rt) = runtime() else {
        return;
    };
    rt.spawn(async move {
        let url = format!("{}/api/show", ollama_url);
        let body = ShowRequest { model: &model };
        let (supports_thinking, supports_vision) = match client()
            .post(&url)
            .timeout(REQUEST_TIMEOUT)
            .json(&body)
            .send()
            .await
        {
            Ok(resp) if resp.status().is_success() => match resp.json::<ShowResponse>().await {
                Ok(show) => {
                    let capabilities = show.capabilities.unwrap_or_default();
                    (
                        capabilities
                            .iter()
                            .any(|capability| capability == "thinking"),
                        capabilities.iter().any(|capability| capability == "vision"),
                    )
                }
                Err(_) => (false, false),
            },
            _ => (false, false),
        };
        let _ = tx
            .send(UiEvent::CapabilitiesLoaded {
                model,
                supports_thinking,
                supports_vision,
            })
            .await;
    });
}

/// Fetch `/api/tags` and publish the model list. Reused when the URL changes
/// in Preferences.
pub(crate) fn request_models(tx: async_channel::Sender<UiEvent>, ollama_url: String) {
    let Ok(rt) = runtime() else {
        let _ = tx.send_blocking(UiEvent::ModelsError(
            "could not start async runtime".to_string(),
        ));
        return;
    };
    rt.spawn(async move {
        let url = format!("{}/api/tags", ollama_url);
        let message = match client().get(&url).timeout(REQUEST_TIMEOUT).send().await {
            Ok(resp) => {
                let status = resp.status();
                if !status.is_success() {
                    let body = resp.text().await.unwrap_or_default();
                    let detail = error_detail(&body);
                    let message = if detail.is_empty() {
                        format!("HTTP {status}")
                    } else {
                        format!("HTTP {status}: {detail}")
                    };
                    let _ = tx.send(UiEvent::ModelsError(message)).await;
                    return;
                }
                match resp.json::<TagsResponse>().await {
                    Ok(tags) => {
                        let names: Vec<String> = tags
                            .models
                            .unwrap_or_default()
                            .into_iter()
                            .map(|model| model.name)
                            .collect();
                        UiEvent::ModelsLoaded(names)
                    }
                    Err(error) => UiEvent::ModelsError(format!("parse error: {error}")),
                }
            }
            Err(error) => UiEvent::ModelsError(format!("connect error: {error}")),
        };
        let _ = tx.send(message).await;
    });
}

/// Run one `/api/chat` request against a history snapshot. Taking the
/// snapshot synchronously in the caller keeps the request bound to the
/// conversation it was sent from even if the user opens another chat while
/// the model is still answering.
#[allow(clippy::too_many_arguments)]
pub(crate) fn spawn_chat(
    tx: async_channel::Sender<UiEvent>,
    model_name: String,
    conversation_id: Option<String>,
    request_id: u64,
    ollama_url: String,
    num_ctx: u32,
    messages_snapshot: Vec<crate::store::StoredMessage>,
    cancel_flag: Arc<Mutex<bool>>,
    think: Option<bool>,
) {
    let Ok(rt) = runtime() else {
        let _ = tx.send_blocking(UiEvent::ChatError {
            request_id,
            message: "could not start async runtime".to_string(),
        });
        return;
    };
    rt.spawn(async move {
        let started = Instant::now();
        let mut first_any_token_secs: Option<f64> = None;
        let mut first_content_token_secs: Option<f64> = None;
        let msgs_req: Vec<ChatMessageReq> = messages_snapshot
            .iter()
            .map(|message| ChatMessageReq {
                role: &message.role,
                content: message.content.clone(),
                images: conversation_id
                    .as_deref()
                    .and_then(|id| request_images(id, &message.images)),
            })
            .collect();
        let req_body = ChatRequest {
            model: model_name,
            messages: msgs_req,
            stream: true,
            think,
            options: ChatOptions { num_ctx },
        };
        let url = format!("{}/api/chat", ollama_url);
        let send = client().post(&url).json(&req_body).send();
        let resp = match tokio::time::timeout(STREAM_IDLE_TIMEOUT, send).await {
            Ok(Ok(resp)) => resp,
            Ok(Err(e)) => {
                let _ = tx
                    .send(UiEvent::ChatError {
                        request_id,
                        message: format!("request error: {e}"),
                    })
                    .await;
                return;
            }
            Err(_) => {
                let _ = tx
                    .send(UiEvent::ChatError {
                        request_id,
                        message: format!(
                            "response timed out after {} seconds",
                            STREAM_IDLE_TIMEOUT.as_secs()
                        ),
                    })
                    .await;
                return;
            }
        };
        let status = resp.status();
        if !status.is_success() {
            let body = resp.text().await.unwrap_or_default();
            let detail = error_detail(&body);
            let message = if detail.is_empty() {
                format!("HTTP {status}")
            } else {
                format!("HTTP {status}: {detail}")
            };
            let _ = tx
                .send(UiEvent::ChatError {
                    request_id,
                    message,
                })
                .await;
            return;
        }
        let mut stream = resp.bytes_stream();
        let mut buf = String::new();
        let mut last_activity = Instant::now();
        loop {
            if cancel_flag.lock().map(|cancel| *cancel).unwrap_or(false) {
                let _ = tx.send(UiEvent::ChatStopped { request_id }).await;
                return;
            }
            // Poll in short slices so pressing Stop takes effect even if the
            // server stalls mid-response, while the idle deadline still caps
            // how long a silent stream may hang.
            let item = match tokio::time::timeout(CANCEL_POLL_INTERVAL, stream.next()).await {
                Ok(item) => item,
                Err(_) => {
                    if last_activity.elapsed() >= STREAM_IDLE_TIMEOUT {
                        let _ = tx
                            .send(UiEvent::ChatError {
                                request_id,
                                message: format!(
                                    "response timed out after {} seconds",
                                    STREAM_IDLE_TIMEOUT.as_secs()
                                ),
                            })
                            .await;
                        return;
                    }
                    continue;
                }
            };
            match item {
                Some(Ok(bytes)) => {
                    last_activity = Instant::now();
                    buf.push_str(&String::from_utf8_lossy(&bytes));
                    while let Some(newline) = buf.find('\n') {
                        let line = buf[..newline].trim().to_string();
                        buf = buf[newline + 1..].to_string();
                        if line.is_empty() {
                            continue;
                        }
                        match serde_json::from_str::<ChatStreamChunk>(&line) {
                            Ok(chunk) => {
                                if let Some(error) =
                                    chunk.error.as_deref().filter(|error| !error.is_empty())
                                {
                                    let _ = tx
                                        .send(UiEvent::ChatError {
                                            request_id,
                                            message: error.to_string(),
                                        })
                                        .await;
                                    return;
                                }
                                if let Some(message) = chunk.message {
                                    if let Some(thinking) = message.thinking {
                                        if !thinking.is_empty() {
                                            if first_any_token_secs.is_none() {
                                                first_any_token_secs =
                                                    Some(started.elapsed().as_secs_f64());
                                            }
                                            let _ = tx
                                                .send(UiEvent::ThinkingToken {
                                                    request_id,
                                                    token: thinking,
                                                })
                                                .await;
                                        }
                                    }
                                    if let Some(content) = message.content {
                                        if !content.is_empty() {
                                            let elapsed = started.elapsed().as_secs_f64();
                                            if first_any_token_secs.is_none() {
                                                first_any_token_secs = Some(elapsed);
                                            }
                                            if first_content_token_secs.is_none() {
                                                first_content_token_secs = Some(elapsed);
                                            }
                                            let _ = tx
                                                .send(UiEvent::ChatToken {
                                                    request_id,
                                                    token: content,
                                                })
                                                .await;
                                        }
                                    }
                                }
                                if chunk.done == Some(true) {
                                    let _ = tx
                                        .send(UiEvent::ChatDone {
                                            request_id,
                                            metrics: ResponseMetrics {
                                                prompt_eval_count: chunk.prompt_eval_count,
                                                eval_count: chunk.eval_count,
                                                total_duration: chunk.total_duration,
                                                load_duration: chunk.load_duration,
                                                prompt_eval_duration: chunk.prompt_eval_duration,
                                                eval_duration: chunk.eval_duration,
                                                first_any_token_secs,
                                                first_content_token_secs,
                                                total_elapsed_secs: Some(
                                                    started.elapsed().as_secs_f64(),
                                                ),
                                            },
                                        })
                                        .await;
                                    return;
                                }
                            }
                            Err(error) => {
                                eprintln!("parse chunk error: {} line={}", error, line);
                            }
                        }
                    }
                }
                Some(Err(e)) => {
                    let _ = tx
                        .send(UiEvent::ChatError {
                            request_id,
                            message: format!("stream error: {e}"),
                        })
                        .await;
                    return;
                }
                None => break,
            }
        }
        let _ = tx
            .send(UiEvent::ChatDone {
                request_id,
                metrics: ResponseMetrics {
                    first_any_token_secs,
                    first_content_token_secs,
                    total_elapsed_secs: Some(started.elapsed().as_secs_f64()),
                    ..Default::default()
                },
            })
            .await;
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_final_stream_chunk_stats() {
        let line = r#"{"model":"qwen","created_at":"2026-01-01T00:00:00Z","message":{"role":"assistant","content":""},"done":true,"done_reason":"stop","total_duration":3000000000,"load_duration":1000000000,"prompt_eval_count":42,"prompt_eval_duration":500000000,"eval_count":84,"eval_duration":1500000000}"#;
        let chunk: ChatStreamChunk = serde_json::from_str(line).unwrap();

        assert_eq!(chunk.done, Some(true));
        assert_eq!(chunk.prompt_eval_count, Some(42));
        assert_eq!(chunk.eval_count, Some(84));
        assert_eq!(chunk.total_duration, Some(3_000_000_000));
        assert_eq!(chunk.load_duration, Some(1_000_000_000));
        assert_eq!(chunk.prompt_eval_duration, Some(500_000_000));
        assert_eq!(chunk.eval_duration, Some(1_500_000_000));

        let metrics = ResponseMetrics {
            prompt_eval_count: chunk.prompt_eval_count,
            eval_count: chunk.eval_count,
            total_duration: chunk.total_duration,
            load_duration: chunk.load_duration,
            prompt_eval_duration: chunk.prompt_eval_duration,
            eval_duration: chunk.eval_duration,
            ..Default::default()
        };
        assert_eq!(chunk.total_tokens(), Some(126));
        assert_eq!(metrics.total_tokens(), Some(126));
        assert_eq!(metrics.prompt_tokens_per_second(), Some(84.0));
        assert_eq!(metrics.output_tokens_per_second(), Some(56.0));
    }

    #[test]
    fn parses_error_stream_chunk() {
        let line = r#"{"error":"model requires more system memory"}"#;
        let chunk: ChatStreamChunk = serde_json::from_str(line).unwrap();
        assert_eq!(
            chunk.error.as_deref(),
            Some("model requires more system memory")
        );
    }
}
