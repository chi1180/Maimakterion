use super::*;

/// The sidebar title of a conversation, for a search result.
pub(crate) fn conversation_title(view: &ChatView, id: &str) -> String {
    let items = view.conversations.lock().unwrap();
    items
        .iter()
        .find(|conversation| conversation.id == id)
        .map(|conversation| {
            if conversation.title.is_empty() {
                "New conversation".to_string()
            } else {
                conversation.title.clone()
            }
        })
        .unwrap_or_else(|| "Conversation".to_string())
}

fn score_label(score: f32, tooltip: &str) -> gtk4::Label {
    let label = gtk4::Label::new(Some(&format!("{score:.0}%")));
    label.add_css_class("caption");
    label.add_css_class("search-score");
    // `nomic-embed-text` sits near 0.5 for unrelated text, so a high score
    // stands out only above roughly 75.
    if score >= 75.0 {
        label.add_css_class("high");
    }
    label.set_valign(gtk4::Align::Center);
    label.set_tooltip_text(Some(tooltip));
    label
}

fn result_body() -> gtk4::Box {
    let body = gtk4::Box::new(gtk4::Orientation::Vertical, 3);
    body.set_margin_top(8);
    body.set_margin_bottom(8);
    body.set_margin_start(12);
    body.set_margin_end(12);
    body
}

fn result_row(body: &gtk4::Box) -> gtk4::ListBoxRow {
    let row = gtk4::ListBoxRow::new();
    row.set_activatable(true);
    row.set_child(Some(body));
    row
}

fn snippet_label(text: &str) -> gtk4::Label {
    let snippet = gtk4::Label::new(Some(text));
    snippet.set_wrap(true);
    snippet.set_xalign(0.0);
    snippet.set_lines(3);
    snippet.set_ellipsize(gtk4::pango::EllipsizeMode::End);
    snippet
}

pub(crate) fn build_result_row(title: &str, hit: &search::Hit) -> gtk4::ListBoxRow {
    let body = result_body();

    let head = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    let role = gtk4::Label::new(Some(if hit.role == "assistant" {
        "Assistant"
    } else {
        "You"
    }));
    role.add_css_class("caption");
    role.add_css_class("dim-label");
    let conversation = gtk4::Label::new(Some(title));
    conversation.add_css_class("caption");
    conversation.add_css_class("dim-label");
    conversation.set_ellipsize(gtk4::pango::EllipsizeMode::End);
    conversation.set_hexpand(true);
    conversation.set_xalign(0.0);

    let score = score_label(
        hit.score,
        "How close this result is to your query (embedding similarity).",
    );

    head.append(&role);
    head.append(&conversation);
    head.append(&score);

    body.append(&head);
    body.append(&snippet_label(&hit.snippet));
    result_row(&body)
}

pub(crate) fn build_conversation_row(
    title: &str,
    hit: &search::ConversationHit,
) -> gtk4::ListBoxRow {
    let body = result_body();

    let head = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    let conversation = gtk4::Label::new(Some(title));
    conversation.set_ellipsize(gtk4::pango::EllipsizeMode::End);
    conversation.set_hexpand(true);
    conversation.set_xalign(0.0);
    conversation.set_tooltip_text(Some(&format!(
        "{} matching message{}",
        hit.matched_messages,
        if hit.matched_messages == 1 { "" } else { "s" }
    )));

    let score = score_label(
        hit.score,
        "Average match score of this conversation's matching messages.",
    );

    head.append(&conversation);
    head.append(&score);

    body.append(&head);
    body.append(&snippet_label(&hit.snippet));
    result_row(&body)
}

pub(crate) fn clear_results(results: &gtk4::ListBox) {
    while let Some(child) = results.first_child() {
        results.remove(&child);
    }
}
