use super::*;

/// Rebuild the WebView log from stored history. Assistant answers use the
/// performance stored with them; answers from before metrics were saved, or
/// that were never measured, fall back to estimated token counts.
pub(crate) fn replay_history(
    chat: &renderer::ChatRenderer,
    conversation_id: &str,
    messages: &[store::StoredMessage],
) {
    chat.reset();
    for (index, message) in messages.iter().enumerate() {
        match message.role.as_str() {
            "user" => {
                let urls: Vec<String> = message
                    .images
                    .iter()
                    .filter_map(|name| attachment_url(conversation_id, name))
                    .collect();
                chat.add_user_with_attachments(message.shown_text(), &urls, &message.files, index);
            }
            "assistant" => {
                chat.begin_assistant(index);
                chat.append_delta(&message.content);
                chat.finish_assistant();
                let metrics = message.metrics.as_ref().map(ResponseMetrics::from);
                let estimated_input = messages[..index]
                    .iter()
                    .map(|message| estimate_tokens(&message.content))
                    .sum::<u64>();
                let estimated_output = estimate_tokens(&message.content);
                chat.set_response_metrics(
                    index,
                    &renderer::ResponseFooterMetrics {
                        input: metrics
                            .as_ref()
                            .and_then(ResponseMetrics::input_tokens)
                            .or(Some(estimated_input)),
                        output: metrics
                            .as_ref()
                            .and_then(ResponseMetrics::output_tokens)
                            .or(Some(estimated_output)),
                        total: metrics
                            .as_ref()
                            .and_then(ResponseMetrics::total_tokens)
                            .or(Some(estimated_input + estimated_output)),
                        generation: metrics.as_ref().and_then(metrics_generation_seconds),
                        first_token: metrics.as_ref().and_then(metrics_first_token_seconds),
                        speed: metrics.as_ref().and_then(metrics_speed),
                        prompt_speed: metrics.as_ref().and_then(metrics_prompt_speed),
                        load: metrics
                            .as_ref()
                            .and_then(|metrics| metrics.load_duration.map(nanos_to_secs)),
                    },
                );
            }
            _ => {}
        }
    }
}
