//! Right-hand chat details panel, context meter and their formatting helpers.

use crate::app::AppState;
use crate::formatting::{format_compact, format_grouped};
use crate::metrics::{
    PerformanceAverages, ResponseMetrics, estimate_tokens, format_seconds, format_speed,
    performance_averages,
};
use crate::renderer;
use crate::store;
use crate::ui::context::UiContext;
use crate::ui::models::selected_model;
use gtk4::prelude::*;
use std::sync::{Arc, Mutex};

/// The context-usage chip in the composer's status bar.
#[derive(Clone)]
pub(crate) struct ContextMeter {
    progress: gtk4::ProgressBar,
    label: gtk4::Label,
    pub(crate) button: gtk4::Button,
}

impl ContextMeter {
    pub(crate) fn new() -> Self {
        let progress = gtk4::ProgressBar::new();
        progress.set_show_text(false);
        progress.set_size_request(72, 6);
        progress.set_valign(gtk4::Align::Center);
        progress.add_css_class("context-progress");

        let caption = gtk4::Label::new(Some("Context"));
        caption.add_css_class("dim-label");
        caption.add_css_class("caption");

        let label = gtk4::Label::new(Some("—%"));
        label.add_css_class("caption");

        let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
        row.append(&caption);
        row.append(&progress);
        row.append(&label);

        let button = gtk4::Button::new();
        button.set_child(Some(&row));
        button.add_css_class("flat");
        button.add_css_class("context-chip");
        button.set_tooltip_text(Some("Context window usage. Click to open Chat details."));

        Self {
            progress,
            label,
            button,
        }
    }

    pub(crate) fn update(&self, limit: u32, prompt: Option<u64>, eval: Option<u64>) {
        self.progress.remove_css_class("warn");
        self.progress.remove_css_class("danger");

        let used = prompt.unwrap_or(0) + eval.unwrap_or(0);
        if used == 0 {
            self.progress.set_fraction(0.0);
            self.label.set_text("—%");
            self.button.set_tooltip_text(Some(&format!(
                "Context window: {} tokens. No response measured yet.",
                limit
            )));
            return;
        }

        let pct = if limit > 0 {
            (used * 100 / limit as u64) as u32
        } else {
            0
        };
        let fraction = if limit > 0 {
            (used as f64 / limit as f64).clamp(0.0, 1.0)
        } else {
            0.0
        };
        self.progress.set_fraction(fraction);
        self.label.set_text(&format!("{pct}%"));
        if pct >= 100 {
            self.progress.add_css_class("danger");
        } else if pct >= 80 {
            self.progress.add_css_class("warn");
        }
        self.button.set_tooltip_text(Some(&format!(
            "Context: {used} / {limit} tokens ({pct}%). Click for the breakdown."
        )));
    }

    pub(crate) fn reset(&self, limit: u32) {
        self.update(limit, None, None);
    }
}

/// The right-hand "Chat details" panel. It is hidden by default and only shown
/// by its header toggle or the context chip; there is no edge peek.
#[derive(Clone)]
pub(crate) struct ChatDetails {
    pub(crate) revealer: gtk4::Revealer,
    pub(crate) toggle: gtk4::ToggleButton,
    content: gtk4::Box,
    scroller: gtk4::ScrolledWindow,
}

impl ChatDetails {
    pub(crate) fn new() -> Self {
        let toggle = gtk4::ToggleButton::new();
        toggle.set_icon_name("sidebar-show-right-symbolic");
        toggle.add_css_class("flat");
        toggle.set_tooltip_text(Some("Chat details"));

        let content = gtk4::Box::new(gtk4::Orientation::Vertical, 20);
        content.set_margin_top(4);
        content.set_margin_bottom(24);
        content.set_margin_start(16);
        content.set_margin_end(16);

        let scroller = gtk4::ScrolledWindow::new();
        scroller.set_policy(gtk4::PolicyType::Never, gtk4::PolicyType::Automatic);
        scroller.set_child(Some(&content));
        scroller.set_vexpand(true);
        scroller.set_size_request(640, -1);

        let root = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
        root.add_css_class("chat-details-panel");
        root.set_size_request(640, -1);

        let header = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
        header.set_margin_top(10);
        header.set_margin_bottom(6);
        header.set_margin_start(16);
        header.set_margin_end(8);
        let title = gtk4::Label::new(Some("Chat details"));
        title.add_css_class("heading");
        title.set_xalign(0.0);
        title.set_hexpand(true);
        header.append(&title);
        root.append(&header);
        root.append(&scroller);

        let revealer = gtk4::Revealer::new();
        revealer.set_transition_type(gtk4::RevealerTransitionType::SlideLeft);
        revealer.set_transition_duration(200);
        revealer.set_reveal_child(false);
        // The revealer inherits hexpand from the panel; left to itself it takes
        // a share of the window's extra width even while it is closed, leaving
        // empty space at the trailing edge. Opt out so a hidden panel collapses
        // to zero width instead of shifting the conversation column.
        revealer.set_hexpand(false);
        revealer.set_child(Some(&root));

        {
            let revealer = revealer.clone();
            toggle.connect_toggled(move |toggle| {
                revealer.set_reveal_child(toggle.is_active());
            });
        }

        Self {
            revealer,
            toggle,
            content,
            scroller,
        }
    }

    pub(crate) fn show(&self) {
        self.toggle.set_active(true);
    }

    /// Expand the panel and scroll its context section into view. Used by the
    /// status-bar context chip.
    pub(crate) fn focus_context(&self) {
        self.show();
        let content = self.content.clone();
        let scroller = self.scroller.clone();
        gtk4::glib::timeout_add_local_once(std::time::Duration::from_millis(80), move || {
            let mut child = content.first_child();
            while let Some(current) = child {
                if current.has_css_class("context-section") {
                    if let Some(bounds) = current.compute_bounds(&content) {
                        scroller
                            .vadjustment()
                            .set_value(f64::from((bounds.y() - 8.0).max(0.0)));
                    }
                    current.add_css_class("context-flash");
                    let current = current.clone();
                    gtk4::glib::timeout_add_local_once(
                        std::time::Duration::from_millis(900),
                        move || current.remove_css_class("context-flash"),
                    );
                    return;
                }
                child = current.next_sibling();
            }
        });
    }
}

const CONTEXT_USER_COLOR: (f64, f64, f64) = (0.208, 0.518, 0.894);
const CONTEXT_ASSISTANT_COLOR: (f64, f64, f64) = (0.569, 0.255, 0.675);

fn rounded_bar_path(cr: &gtk4::cairo::Context, width: f64, height: f64, radius: f64) {
    let radius = radius.min(width / 2.0).min(height / 2.0);
    cr.new_sub_path();
    cr.arc(
        width - radius,
        radius,
        radius,
        -std::f64::consts::FRAC_PI_2,
        0.0,
    );
    cr.arc(
        width - radius,
        height - radius,
        radius,
        0.0,
        std::f64::consts::FRAC_PI_2,
    );
    cr.arc(
        radius,
        height - radius,
        radius,
        std::f64::consts::FRAC_PI_2,
        std::f64::consts::PI,
    );
    cr.arc(
        radius,
        radius,
        radius,
        std::f64::consts::PI,
        1.5 * std::f64::consts::PI,
    );
    cr.close_path();
}

/// Stacked context bar: the user's share, the assistant's share, and the free
/// remainder of the context window.
fn context_graph(user: f64, assistant: f64) -> gtk4::DrawingArea {
    let area = gtk4::DrawingArea::new();
    area.set_content_height(12);
    area.set_hexpand(true);
    area.add_css_class("context-graph");
    area.set_draw_func(move |_, cr, width, height| {
        let width = width as f64;
        let height = height as f64;
        rounded_bar_path(cr, width, height, height / 2.0);
        cr.clip();
        cr.set_source_rgba(0.5, 0.5, 0.5, 0.18);
        cr.rectangle(0.0, 0.0, width, height);
        let _ = cr.fill();

        let mut x = 0.0;
        for (fraction, color) in [
            (user, CONTEXT_USER_COLOR),
            (assistant, CONTEXT_ASSISTANT_COLOR),
        ] {
            let segment = width * fraction.clamp(0.0, 1.0);
            if segment <= 0.0 {
                continue;
            }
            cr.set_source_rgb(color.0, color.1, color.2);
            cr.rectangle(x, 0.0, segment, height);
            let _ = cr.fill();
            x += segment;
        }
    });
    area
}

fn context_legend_row(class: &str, title: &str, tokens: u64, limit: u64) -> gtk4::Box {
    let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    row.set_margin_top(3);
    row.set_margin_bottom(3);
    let dot = gtk4::Label::new(Some("●"));
    dot.add_css_class("context-swatch");
    dot.add_css_class(class);
    let title = detail_text(title, "");
    title.set_hexpand(true);
    let percent = if limit > 0 {
        (tokens as f64 / limit as f64 * 100.0).clamp(0.0, 100.0)
    } else {
        0.0
    };
    let value = detail_text(
        &format!("{} · {:.0}%", format_grouped(tokens), percent),
        "caption",
    );
    value.add_css_class("dim-label");
    row.append(&dot);
    row.append(&title);
    row.append(&value);
    row
}

fn message_preview(content: &str) -> String {
    let line = content
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or("");
    let mut preview: String = line.chars().take(70).collect();
    if line.chars().count() > 70 {
        preview.push('…');
    }
    preview
}

/// Rebuild the right panel from the open conversation and the metrics of the
/// latest answer. Only the latest response carries real timings.
pub(crate) fn refresh_chat_details(
    details: &ChatDetails,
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
            return details_empty(details);
        };
        let items = conversations.lock().unwrap();
        items
            .iter()
            .find(|conversation| conversation.id == id)
            .cloned()
    };
    let Some(conversation) = conversation else {
        return details_empty(details);
    };
    let last_is_assistant = conversation
        .messages
        .last()
        .map(|message| message.role == "assistant")
        .unwrap_or(false);
    // Performance comes from the stored answers so it survives a restart.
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
    // Unlike the token counts above (latest exchange), the Performance
    // section averages every measured answer in the conversation. Model
    // load is averaged only over answers that actually loaded the model;
    // see `performance_averages`.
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
            if conversation.messages.len() == 1 {
                ""
            } else {
                "s"
            }
        ),
        "caption",
    );
    subtitle.add_css_class("dim-label");
    details.content.append(&subtitle);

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
fn performance_rows(averages: PerformanceAverages) -> Vec<(&'static str, String, String)> {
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

fn detail_text(text: &str, class: &str) -> gtk4::Label {
    let label = gtk4::Label::new(Some(text));
    label.set_halign(gtk4::Align::Start);
    label.set_xalign(0.0);
    if !class.is_empty() {
        label.add_css_class(class);
    }
    label
}

fn detail_section(title: &str, description: Option<&str>) -> gtk4::Box {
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

fn detail_card() -> gtk4::Box {
    let card = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    card.add_css_class("detail-card");
    card
}

fn detail_stat_card(icon: &str, value: &str, caption: &str) -> gtk4::Box {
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

fn detail_group_card(rows: &[(&str, String, String)]) -> gtk4::Box {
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
        let state = ctx.state.clone();
        let conversations = ctx.conversations.clone();
        let current_id = ctx.current_id.clone();
        let model_dropdown = ctx.model_dropdown.clone();
        let chat = ctx.chat.clone();
        ctx.meter.button.connect_clicked(move |_| {
            refresh_chat_details(
                &details,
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
        let state = ctx.state.clone();
        let conversations = ctx.conversations.clone();
        let current_id = ctx.current_id.clone();
        let model_dropdown = ctx.model_dropdown.clone();
        let chat = ctx.chat.clone();
        ctx.details.toggle.connect_toggled(move |toggle| {
            if toggle.is_active() {
                refresh_chat_details(
                    &details,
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
