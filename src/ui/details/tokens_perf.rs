use super::*;

pub(crate) fn tokens(
    details: &ChatDetails,
    conversation: &store::Conversation,
    metrics: Option<&ResponseMetrics>,
) {
    // Token counts: reported by Ollama for the latest answer, estimated
    // locally otherwise.
    let last_assistant = conversation
        .messages
        .iter()
        .rposition(|message| message.role == "assistant");
    let (estimated_input, estimated_output) = match last_assistant {
        Some(index) => (
            conversation.messages[..index]
                .iter()
                .map(|message| estimate_tokens(&message.content))
                .sum(),
            estimate_tokens(&conversation.messages[index].content),
        ),
        None => (
            conversation
                .messages
                .iter()
                .map(|message| estimate_tokens(&message.content))
                .sum(),
            0,
        ),
    };
    let reported_input = metrics.as_ref().and_then(|m| m.input_tokens());
    let reported_output = metrics.as_ref().and_then(|m| m.output_tokens());
    let reported_total = metrics.as_ref().and_then(|m| m.total_tokens());
    let input_tokens = reported_input.unwrap_or(estimated_input);
    let output_tokens = reported_output.unwrap_or(estimated_output);
    let total_tokens = reported_total.unwrap_or(input_tokens + output_tokens);

    let usage = detail_section("Tokens", Some("For the latest exchange."));
    let stats = gtk4::Box::new(gtk4::Orientation::Horizontal, 10);
    stats.set_homogeneous(true);
    stats.append(&detail_stat_card(
        "document-send-symbolic",
        &format!(
            "{}{}",
            if reported_input.is_some() { "" } else { "~" },
            format_compact(input_tokens)
        ),
        "Input",
    ));
    stats.append(&detail_stat_card(
        "document-save-symbolic",
        &format!(
            "{}{}",
            if reported_output.is_some() { "" } else { "~" },
            format_compact(output_tokens)
        ),
        "Output",
    ));
    stats.append(&detail_stat_card(
        "view-list-symbolic",
        &format!(
            "{}{}",
            if reported_total.is_some() { "" } else { "~" },
            format_compact(total_tokens)
        ),
        "Total",
    ));
    usage.append(&stats);
    details.content.append(&usage);

}

pub(crate) fn performance(details: &ChatDetails, averages: PerformanceAverages) {
    let performance_description = if averages.has_any() {
        let plural = |count: usize| if count == 1 { "" } else { "s" };
        let averaged = format!(
            "Averaged over all {} measured answer{}.",
            averages.measured_answers,
            plural(averages.measured_answers)
        );
        let loads = match averages.model_load_count {
            0 => " No answer (re)loaded the model.".to_string(),
            count => format!(
                " Model load is averaged over the {} actual load{}.",
                count,
                plural(count)
            ),
        };
        format!("{averaged}{loads}")
    } else {
        "Send a message to measure performance.".to_string()
    };
    let performance = detail_section("Performance", Some(&performance_description));
    performance.append(&detail_group_card(&performance_rows(averages)));
    details.content.append(&performance);


}
