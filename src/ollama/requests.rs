use super::*;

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

