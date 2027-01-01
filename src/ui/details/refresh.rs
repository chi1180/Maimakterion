use super::*;

/// Token counts from the latest assistant answer that recorded metrics.
/// Older answers without metrics are skipped so an unmeasured reply does not
/// erase the last known context reading.
pub(crate) fn latest_context_usage(
    conversation: &store::Conversation,
) -> Option<(Option<u64>, Option<u64>)> {
    conversation
        .messages
        .iter()
        .rev()
        .filter(|message| message.role == "assistant")
        .find_map(|message| message.metrics.as_ref())
        .map(|metrics| (metrics.prompt_eval_count, metrics.eval_count))
}

/// Rebuild the right panel from the open conversation and the metrics of the
/// latest answer. Only the latest response carries real timings.
pub(crate) fn refresh_chat_details(
    details: &ChatDetails,
    meter: &ContextMeter,
    state: &Arc<Mutex<AppState>>,
    conversations: &Arc<Mutex<Vec<store::Conversation>>>,
    current_id: &Arc<Mutex<Option<String>>>,
    model_dropdown: &gtk4::DropDown,
    chat: &renderer::ChatRenderer,
) {
    while let Some(child) = details.content.first_child() {
        details.content.remove(&child);
    }

    let limit = state.lock().unwrap().num_ctx;
    let conversation = {
        let Some(id) = current_id.lock().unwrap().clone() else {
            meter.reset(limit);
            return details_empty(details);
        };
        let items = conversations.lock().unwrap();
        items
            .iter()
            .find(|conversation| conversation.id == id)
            .cloned()
    };
    let Some(conversation) = conversation else {
        meter.reset(limit);
        return details_empty(details);
    };
    if let Some((prompt, eval)) = latest_context_usage(&conversation) {
        meter.update(limit, prompt, eval);
    } else {
        meter.reset(limit);
    }
    let last_is_assistant = conversation
        .messages
        .last()
        .map(|message| message.role == "assistant")
        .unwrap_or(false);
    let metrics = if last_is_assistant {
        conversation
            .messages
            .iter()
            .rev()
            .find(|message| message.role == "assistant")
            .and_then(|message| message.metrics.as_ref())
            .map(ResponseMetrics::from)
    } else {
        None
    };
    let all_metrics: Vec<ResponseMetrics> = conversation
        .messages
        .iter()
        .filter(|message| message.role == "assistant")
        .filter_map(|message| message.metrics.as_ref())
        .map(ResponseMetrics::from)
        .collect();
    let averages = performance_averages(&all_metrics);
    let model = conversation
        .model
        .clone()
        .or_else(|| selected_model(model_dropdown))
        .unwrap_or_else(|| "unknown".to_string());

    let title = detail_text(
        if conversation.title.is_empty() {
            "New conversation"
        } else {
            conversation.title.as_str()
        },
        "title-3",
    );
    title.set_wrap(true);
    details.content.append(&title);
    let subtitle = detail_text(
        &format!(
            "{model} · {} message{}",
            conversation.messages.len(),
            if conversation.messages.len() == 1 { "" } else { "s" }
        ),
        "caption",
    );
    subtitle.add_css_class("dim-label");
    details.content.append(&subtitle);

    tokens_perf::tokens(details, &conversation, metrics.as_ref());
    tokens_perf::performance(details, averages);
    context_log::context_usage(details, &conversation, limit);
    context_log::message_log(details, &conversation, chat);
}
