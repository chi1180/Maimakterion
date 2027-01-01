use super::*;

pub(crate) fn details_empty(details: &ChatDetails) {
    let label = detail_text(
        "Start a conversation to see its model, token usage and context breakdown.",
        "dim-label",
    );
    label.set_wrap(true);
    details.content.append(&label);
}

/// Show or hide the thinking chip without changing the status bar's layout.
/// The chip keeps its slot at all times, so turning thinking on or off never
/// reflows the message log or the details panel.
pub(crate) fn set_think_chip(chip: &gtk4::Button, active: bool) {
    chip.set_opacity(if active { 1.0 } else { 0.0 });
    chip.set_can_target(active);
    chip.set_sensitive(active);
}

/// Performance rows for the details panel, averaged over every measured
/// answer in the conversation (model load: only over actual loads).
pub(crate) fn performance_rows(averages: PerformanceAverages) -> Vec<(&'static str, String, String)> {
    let row = |icon, title: &str, value: String| (icon, title.to_string(), value);
    vec![
        row(
            "preferences-system-time-symbolic",
            "Generation time",
            format_seconds(averages.generation_secs),
        ),
        row(
            "alarm-symbolic",
            "Time to first token",
            format_seconds(averages.first_token_secs),
        ),
        row(
            "power-profile-performance-symbolic",
            "Generation speed",
            format_speed(averages.generation_speed),
        ),
        row(
            "document-send-symbolic",
            "Prompt speed",
            format_speed(averages.prompt_speed),
        ),
        row(
            "drive-harddisk-symbolic",
            "Model load",
            format_seconds(averages.model_load_secs),
        ),
        row(
            "system-run-symbolic",
            "Total time",
            format_seconds(averages.total_secs),
        ),
    ]
}

pub(crate) fn detail_text(text: &str, class: &str) -> gtk4::Label {
    let label = gtk4::Label::new(Some(text));
    label.set_halign(gtk4::Align::Start);
    label.set_xalign(0.0);
    if !class.is_empty() {
        label.add_css_class(class);
    }
    label
}

pub(crate) fn detail_section(title: &str, description: Option<&str>) -> gtk4::Box {
    let section = gtk4::Box::new(gtk4::Orientation::Vertical, 7);
    section.append(&detail_text(title, "heading"));
    if let Some(description) = description {
        let label = detail_text(description, "caption");
        label.add_css_class("dim-label");
        label.set_wrap(true);
        section.append(&label);
    }
    section
}

pub(crate) fn detail_card() -> gtk4::Box {
    let card = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    card.add_css_class("detail-card");
    card
}

pub(crate) fn detail_stat_card(icon: &str, value: &str, caption: &str) -> gtk4::Box {
    let card = gtk4::Box::new(gtk4::Orientation::Horizontal, 10);
    card.add_css_class("detail-stat");
    card.set_hexpand(true);

    let image = gtk4::Image::from_icon_name(icon);
    image.set_pixel_size(18);
    image.set_valign(gtk4::Align::Start);
    image.add_css_class("detail-stat-icon");
    card.append(&image);

    let text = gtk4::Box::new(gtk4::Orientation::Vertical, 2);
    text.set_hexpand(true);
    text.append(&detail_text(value, "title-2"));
    let caption = detail_text(caption, "caption");
    caption.add_css_class("dim-label");
    text.append(&caption);
    card.append(&text);
    card
}

pub(crate) fn detail_group_card(rows: &[(&str, String, String)]) -> gtk4::Box {
    let card = detail_card();
    for (index, (icon, title, value)) in rows.iter().enumerate() {
        if index > 0 {
            let separator = gtk4::Separator::new(gtk4::Orientation::Horizontal);
            separator.add_css_class("detail-separator");
            card.append(&separator);
        }
        let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 12);
        row.set_margin_top(4);
        row.set_margin_bottom(4);
        let image = gtk4::Image::from_icon_name(icon);
        image.set_pixel_size(16);
        image.set_valign(gtk4::Align::Center);
        image.add_css_class("detail-stat-icon");
        let title = detail_text(title, "");
        title.set_hexpand(true);
        let value = detail_text(value, "");
        value.set_halign(gtk4::Align::End);
        row.append(&image);
        row.append(&title);
        row.append(&value);
        card.append(&row);
    }
    card
}
pub(crate) fn wire_details_buttons(ctx: &UiContext) {
    let ctx_limit = ctx
        .state
        .lock()
        .map(|state| state.num_ctx)
        .unwrap_or(crate::settings::DEFAULT_NUM_CTX);
    ctx.meter.reset(ctx_limit);
    {
        let details = ctx.details.clone();
        let meter = ctx.meter.clone();
        let state = ctx.state.clone();
        let conversations = ctx.conversations.clone();
        let current_id = ctx.current_id.clone();
        let model_dropdown = ctx.model_dropdown.clone();
        let chat = ctx.chat.clone();
        ctx.meter.button.connect_clicked(move |_| {
            refresh_chat_details(
                &details,
                &meter,
                &state,
                &conversations,
                &current_id,
                &model_dropdown,
                &chat,
            );
            details.focus_context();
        });
    }
    {
        // Opening the panel from the header always shows fresh numbers.
        let details = ctx.details.clone();
        let meter = ctx.meter.clone();
        let state = ctx.state.clone();
        let conversations = ctx.conversations.clone();
        let current_id = ctx.current_id.clone();
        let model_dropdown = ctx.model_dropdown.clone();
        let chat = ctx.chat.clone();
        ctx.details.toggle.connect_toggled(move |toggle| {
            if toggle.is_active() {
                refresh_chat_details(
                    &details,
                    &meter,
                    &state,
                    &conversations,
                    &current_id,
                    &model_dropdown,
                    &chat,
                );
            }
        });
    }
}
