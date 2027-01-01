use super::*;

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

