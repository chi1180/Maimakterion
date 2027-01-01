use super::*;


/// Index a list of conversations, reading each one from disk as it is reached
/// so the whole corpus is never held in memory at once.
#[allow(clippy::too_many_arguments)]
pub(crate) fn batch(
    index: &mut SearchIndex,
    runtime: &tokio::runtime::Runtime,
    client: &reqwest::Client,
    url: &Arc<Mutex<String>>,
    conversations_dir: &Path,
    conversation_ids: Vec<String>,
    enabled: &AtomicBool,
    events: &async_channel::Sender<IndexEvent>,
) {
    let total = conversation_ids.len();
    let mut indexed = 0usize;
    let mut failed = 0usize;
    for (position, id) in conversation_ids.iter().enumerate() {
        if !enabled.load(Ordering::Relaxed) {
            break;
        }
        if let Some(conversation) = crate::store::load_one_in(conversations_dir, id) {
            // Fast path: nothing changed since the last pass, so there is no
            // need to even plan the conversation.
            let fresh = matches!(
                index.indexed_at(&conversation.id),
                Ok(Some(at)) if at == conversation.updated_at
            );
            if !fresh {
                match index_one(index, runtime, client, url, &conversation) {
                    Ok(()) => indexed += 1,
                    Err(error) => {
                        failed += 1;
                        eprintln!("search: could not index {}: {error}", conversation.id);
                        let _ = events.send_blocking(IndexEvent::Failed(error));
                    }
                }
            }
        }
        let _ = events.send_blocking(IndexEvent::Progress {
            done: position + 1,
            total,
        });
    }
    let _ = events.send_blocking(IndexEvent::Finished { indexed, failed });
}

/// Index one conversation, embedding only the chunks that changed.
pub(crate) fn index_one(
    index: &mut SearchIndex,
    runtime: &tokio::runtime::Runtime,
    client: &reqwest::Client,
    url: &Arc<Mutex<String>>,
    conversation: &Conversation,
) -> Result<(), String> {
    let plan = index
        .plan(conversation)
        .map_err(|error| format!("plan: {error}"))?;
    if plan.is_empty() {
        index
            .mark_indexed(&conversation.id, conversation.updated_at)
            .map_err(|error| format!("mark: {error}"))?;
        return Ok(());
    }

    let mut inputs = Vec::with_capacity(plan.chunk_count());
    for message in &plan.pending {
        for chunk in &message.chunks {
            inputs.push(format!("{DOC_PREFIX}{chunk}"));
        }
    }
    let embeddings = if inputs.is_empty() {
        Vec::new()
    } else {
        let endpoint = current_url(url);
        runtime.block_on(embed_all(client, &endpoint, &inputs))?
    };
    index
        .apply(
            &conversation.id,
            conversation.updated_at,
            &plan,
            &embeddings,
        )
        .map_err(|error| format!("apply: {error}"))
}

pub(crate) fn run_search(
    index: &SearchIndex,
    runtime: &tokio::runtime::Runtime,
    client: &reqwest::Client,
    url: &Arc<Mutex<String>>,
    query: &str,
    limit: usize,
) -> SearchReply {
    let text = query.trim();
    if text.is_empty() {
        return SearchReply::Hits(Vec::new());
    }
    let endpoint = current_url(url);
    let input = format!("{QUERY_PREFIX}{text}");
    let mut embeddings = match runtime.block_on(embed_all(client, &endpoint, &[input])) {
        Ok(embeddings) => embeddings,
        Err(error) => return SearchReply::Error(error),
    };
    if embeddings.is_empty() {
        return SearchReply::Error("Ollama returned no embedding".to_string());
    }
    match index.search(text, &embeddings.remove(0), limit) {
        Ok(hits) => SearchReply::Hits(hits),
        Err(error) => SearchReply::Error(format!("query: {error}")),
    }
}

pub(crate) fn current_url(url: &Arc<Mutex<String>>) -> String {
    url.lock().map(|url| url.clone()).unwrap_or_default()
}

/// Embed every input, in batches, against Ollama's `/api/embed`.
async fn embed_all(
    client: &reqwest::Client,
    ollama_url: &str,
    inputs: &[String],
) -> Result<Vec<Vec<f32>>, String> {
    let mut vectors = Vec::with_capacity(inputs.len());
    for batch in inputs.chunks(EMBED_BATCH) {
        vectors.extend(embed(client, ollama_url, batch).await?);
    }
    Ok(vectors)
}

async fn embed(
    client: &reqwest::Client,
    ollama_url: &str,
    inputs: &[String],
) -> Result<Vec<Vec<f32>>, String> {
    #[derive(serde::Serialize)]
    struct Request<'a> {
        model: &'a str,
        input: &'a [String],
    }
    #[derive(serde::Deserialize)]
    struct Response {
        embeddings: Option<Vec<Vec<f32>>>,
    }

    let endpoint = format!("{}/api/embed", ollama_url.trim_end_matches('/'));
    let response = client
        .post(&endpoint)
        .json(&Request {
            model: EMBED_MODEL,
            input: inputs,
        })
        .send()
        .await
        .map_err(|error| format!("request error: {error}"))?;
    if !response.status().is_success() {
        return Err(format!(
            "HTTP {} — is `{EMBED_MODEL}` installed? Try `ollama pull {EMBED_MODEL}`",
            response.status()
        ));
    }
    let body: Response = response
        .json()
        .await
        .map_err(|error| format!("parse error: {error}"))?;
    body.embeddings
        .ok_or_else(|| "Ollama returned no embeddings".to_string())
}

