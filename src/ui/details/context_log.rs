use super::*;

pub(crate) fn context_usage(details: &ChatDetails, conversation: &store::Conversation, limit: u32) {
    // Context usage: the graph splits the window by message role and the log
    // lists the latest messages with their estimated size.
    let user_tokens: u64 = conversation
        .messages
        .iter()
        .filter(|message| message.role == "user")
        .map(|message| estimate_tokens(&message.content))
        .sum();
    let assistant_tokens: u64 = conversation
        .messages
        .iter()
        .filter(|message| message.role == "assistant")
        .map(|message| estimate_tokens(&message.content))
        .sum();
    let used = user_tokens + assistant_tokens;
    let limit64 = limit as u64;
    let free = limit64.saturating_sub(used);
    let (user_fraction, assistant_fraction) = if limit64 > 0 {
        (
            user_tokens as f64 / limit64 as f64,
            assistant_tokens as f64 / limit64 as f64,
        )
    } else {
        (0.0, 0.0)
    };

    let context_section = detail_section(
        "Context usage",
        Some(
            "Estimated from the conversation text. The graph shows user and assistant shares of the context window.",
        ),
    );
    context_section.add_css_class("context-section");
    context_section.append(&context_graph(user_fraction, assistant_fraction));
    let legend = detail_card();
    legend.append(&context_legend_row(
        "context-swatch-user",
        "Your messages",
        user_tokens,
        limit64,
    ));
    legend.append(&context_legend_row(
        "context-swatch-assistant",
        "Assistant replies",
        assistant_tokens,
        limit64,
    ));
    legend.append(&context_legend_row(
        "context-swatch-free",
        "Free",
        free,
        limit64,
    ));
    context_section.append(&legend);
    let summary = detail_text(
        &format!(
            "{} / {} tokens used",
            format_grouped(used),
            format_grouped(limit64)
        ),
        "caption",
    );
    summary.add_css_class("dim-label");
    context_section.append(&summary);
    details.content.append(&context_section);

}

pub(crate) fn message_log(details: &ChatDetails, conversation: &store::Conversation, chat: &renderer::ChatRenderer) {
    let log_section = detail_section(
        "Message log",
        Some("All messages and their estimated size. Scroll to see older messages."),
    );
    let log_card = detail_card();
    // One index per user/assistant exchange, starting at 1.
    let mut exchange_index = 0usize;
    let indexed_messages: Vec<(usize, usize, &store::StoredMessage)> = conversation
        .messages
        .iter()
        .enumerate()
        .map(|(message_index, message)| {
            if message.role == "user" {
                exchange_index += 1;
            }
            (message_index, exchange_index.max(1), message)
        })
        .collect();
    for (row_index, (message_index, exchange_index, message)) in
        indexed_messages.iter().copied().rev().enumerate()
    {
        if row_index > 0 {
            let separator = gtk4::Separator::new(gtk4::Orientation::Horizontal);
            separator.add_css_class("detail-separator");
            log_card.append(&separator);
        }
        let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 10);
        row.set_margin_top(4);
        row.set_margin_bottom(4);
        let is_user = message.role == "user";
        let icon = gtk4::Image::from_icon_name(if is_user {
            "avatar-default-symbolic"
        } else {
            "chat-message-new-symbolic"
        });
        icon.set_pixel_size(16);
        icon.set_valign(gtk4::Align::Start);
        icon.add_css_class("detail-stat-icon");
        let text = gtk4::Box::new(gtk4::Orientation::Vertical, 1);
        text.set_hexpand(true);
        let role_line = gtk4::Box::new(gtk4::Orientation::Horizontal, 4);
        let role = detail_text(if is_user { "User" } else { "Assistant" }, "caption");
        role.add_css_class("dim-label");
        let index = detail_text(&exchange_index.to_string(), "caption");
        role_line.append(&role);
        role_line.append(&index);
        let preview = detail_text(&message_preview(message.shown_text()), "caption");
        preview.set_ellipsize(gtk4::pango::EllipsizeMode::End);
        preview.set_max_width_chars(32);
        text.append(&role_line);
        text.append(&preview);
        let tokens = detail_text(
            &format!("~{}", format_compact(estimate_tokens(&message.content))),
            "caption",
        );
        tokens.add_css_class("dim-label");
        tokens.set_valign(gtk4::Align::Center);
        row.append(&icon);
        row.append(&text);
        row.append(&tokens);
        // Clicking a log row scrolls the conversation to that message.
        row.set_cursor_from_name(Some("pointer"));
        row.set_tooltip_text(Some("Show this message in the conversation"));
        {
            let chat = chat.clone();
            let click = gtk4::GestureClick::new();
            click.connect_released(move |_, _, _, _| chat.scroll_to_message(message_index));
            row.add_controller(click);
        }
        log_card.append(&row);
    }
    // Show all messages (latest first), but keep the visible area compact (~8 rows) with scrolling.
    let log_scroller = gtk4::ScrolledWindow::new();
    log_scroller.set_policy(gtk4::PolicyType::Never, gtk4::PolicyType::Automatic);
    log_scroller.set_propagate_natural_height(true);
    log_scroller.set_max_content_height(360);
    log_scroller.set_child(Some(&log_card));
    log_section.append(&log_scroller);
    details.content.append(&log_section);
}
