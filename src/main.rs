mod assets;
mod renderer;
mod search;
mod settings;
mod store;

use futures_util::StreamExt;
use gtk4::gio::prelude::*;
use gtk4::prelude::*;
use gtk4::subclass::prelude::ObjectSubclassIsExt;
use libadwaita as adw;
use libadwaita::prelude::*;
use serde::{Deserialize, Serialize};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::{Arc, Mutex};

/// Token counts and timings reported by Ollama for one completed answer,
/// plus the wall-clock times measured by the client.
#[derive(Clone, Debug, Default)]
struct ResponseMetrics {
    prompt_eval_count: Option<u64>,
    eval_count: Option<u64>,
    total_duration: Option<u64>,
    load_duration: Option<u64>,
    prompt_eval_duration: Option<u64>,
    eval_duration: Option<u64>,
    /// Seconds from the request being sent to the first thinking or content
    /// token, whichever arrived first.
    first_any_token_secs: Option<f64>,
    /// Seconds from the request being sent to the first content token.
    first_content_token_secs: Option<f64>,
    /// Seconds from the request being sent until the stream completed.
    total_elapsed_secs: Option<f64>,
}

impl ResponseMetrics {
    /// Input tokens Ollama evaluated for this request's prompt.
    fn input_tokens(&self) -> Option<u64> {
        self.prompt_eval_count
    }

    /// Output tokens the model generated for this request.
    fn output_tokens(&self) -> Option<u64> {
        self.eval_count
    }

    /// Input plus output tokens, only when Ollama reported both halves.
    fn total_tokens(&self) -> Option<u64> {
        match (self.prompt_eval_count, self.eval_count) {
            (Some(input), Some(output)) => Some(input + output),
            _ => None,
        }
    }

    /// Prompt-evaluation throughput. It excludes model loading and is only
    /// known when Ollama returned both the count and the duration.
    fn prompt_tokens_per_second(&self) -> Option<f64> {
        tokens_per_second(self.prompt_eval_count, self.prompt_eval_duration)
    }

    /// Generation throughput, `eval_count / eval_duration`. Model loading is
    /// reported separately by `load_duration` and is not part of this rate.
    fn output_tokens_per_second(&self) -> Option<f64> {
        tokens_per_second(self.eval_count, self.eval_duration)
    }
}

impl From<&ResponseMetrics> for store::StoredMetrics {
    fn from(metrics: &ResponseMetrics) -> Self {
        Self {
            prompt_eval_count: metrics.prompt_eval_count,
            eval_count: metrics.eval_count,
            total_duration: metrics.total_duration,
            load_duration: metrics.load_duration,
            prompt_eval_duration: metrics.prompt_eval_duration,
            eval_duration: metrics.eval_duration,
            first_any_token_secs: metrics.first_any_token_secs,
            first_content_token_secs: metrics.first_content_token_secs,
            total_elapsed_secs: metrics.total_elapsed_secs,
        }
    }
}

impl From<&store::StoredMetrics> for ResponseMetrics {
    fn from(metrics: &store::StoredMetrics) -> Self {
        Self {
            prompt_eval_count: metrics.prompt_eval_count,
            eval_count: metrics.eval_count,
            total_duration: metrics.total_duration,
            load_duration: metrics.load_duration,
            prompt_eval_duration: metrics.prompt_eval_duration,
            eval_duration: metrics.eval_duration,
            first_any_token_secs: metrics.first_any_token_secs,
            first_content_token_secs: metrics.first_content_token_secs,
            total_elapsed_secs: metrics.total_elapsed_secs,
        }
    }
}

#[derive(Clone, Debug)]
enum UiEvent {
    ModelsLoaded(Vec<String>),
    ModelsError(String),
    CapabilitiesLoaded {
        model: String,
        supports_thinking: bool,
        supports_vision: bool,
    },
    ChatToken {
        request_id: u64,
        token: String,
    },
    ThinkingToken {
        request_id: u64,
        token: String,
    },
    ChatDone {
        request_id: u64,
        metrics: ResponseMetrics,
    },
    ChatError {
        request_id: u64,
        message: String,
    },
    // User pressed stop: same cleanup as ChatError (keep the partial
    // answer) but not an error, so no error bubble is shown.
    ChatStopped {
        request_id: u64,
    },
    Renderer(renderer::RendererEvent),
}

const MAX_ATTACHMENTS: usize = 12;
const MAX_TEXT_ATTACHMENT: usize = 1024 * 1024;
const MAX_IMAGE_ATTACHMENT: usize = 16 * 1024 * 1024;

/// Whether the sidebar's pinned section is expanded. It starts collapsed and
/// the choice survives refreshes for as long as the app runs.
static PINNED_EXPANDED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

#[derive(Clone)]
enum PendingKind {
    Image {
        bytes: Vec<u8>,
        texture: gtk4::gdk::Texture,
        extension: String,
    },
    Text(String),
}

#[derive(Clone)]
struct PendingAttachment {
    id: String,
    display_name: String,
    kind: PendingKind,
}

impl PendingAttachment {
    fn image(
        display_name: String,
        bytes: Vec<u8>,
        texture: gtk4::gdk::Texture,
        extension: String,
    ) -> Self {
        Self {
            id: gtk4::glib::uuid_string_random().to_string(),
            display_name,
            kind: PendingKind::Image {
                bytes,
                texture,
                extension,
            },
        }
    }

    fn text(display_name: String, content: String) -> Self {
        Self {
            id: gtk4::glib::uuid_string_random().to_string(),
            display_name,
            kind: PendingKind::Text(content),
        }
    }
}

#[derive(Debug, Serialize)]
struct ChatRequest<'a> {
    model: String,
    messages: Vec<ChatMessageReq<'a>>,
    stream: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    think: Option<bool>,
    options: ChatOptions,
}

#[derive(Debug, Serialize)]
struct ChatMessageReq<'a> {
    role: &'a str,
    content: String,
    /// Base64 image bytes; omitted for text-only messages.
    #[serde(skip_serializing_if = "Option::is_none")]
    images: Option<Vec<String>>,
}

#[derive(Debug, Serialize)]
struct ChatOptions {
    num_ctx: u32,
}

#[derive(Debug, Deserialize)]
struct TagsResponse {
    models: Option<Vec<TagModel>>,
}

#[derive(Debug, Deserialize)]
struct TagModel {
    name: String,
}

#[derive(Debug, Deserialize)]
struct ChatStreamChunk {
    message: Option<ChatMessageResp>,
    done: Option<bool>,
    prompt_eval_count: Option<u64>,
    eval_count: Option<u64>,
    total_duration: Option<u64>,
    load_duration: Option<u64>,
    prompt_eval_duration: Option<u64>,
    eval_duration: Option<u64>,
    #[allow(dead_code)]
    error: Option<String>,
}

#[derive(Debug, Deserialize)]
struct ChatMessageResp {
    content: Option<String>,
    thinking: Option<String>,
}

#[derive(Debug, Serialize)]
struct ShowRequest<'a> {
    model: &'a str,
}

#[derive(Debug, Deserialize)]
struct ShowResponse {
    capabilities: Option<Vec<String>>,
}

/// The latest exchange held aside while its user prompt is being edited.
/// The stored conversation is left untouched until the edit is sent or
/// cancelled, so cancelling can restore it without rewriting the file.
#[derive(Clone, Debug)]
struct EditStash {
    conversation_id: String,
    start_index: usize,
    /// Latest user message and the answer (or stopped partial answer) after it.
    messages: Vec<store::StoredMessage>,
    /// Whether `messages` ends with a partial answer captured mid-stream.
    /// That answer only lived in `AppState`, so cancelling must also persist it.
    partial_assistant: bool,
}

#[derive(Clone)]
struct AppState {
    ollama_url: String,
    num_ctx: u32,
    messages: Vec<store::StoredMessage>,
    is_generating: bool,
    cancel_flag: Arc<Mutex<bool>>,
    current_assistant: String,
    /// Identifies the current request so late events from a stopped or
    /// superseded generation cannot touch the conversation.
    active_request: u64,
    edit_stash: Option<EditStash>,
    think: bool,
    supports_thinking: bool,
    supports_vision: bool,
}

impl AppState {
    fn new(settings: &settings::Settings) -> Self {
        Self {
            ollama_url: settings.ollama_url.clone(),
            num_ctx: settings.num_ctx,
            messages: Vec::new(),
            is_generating: false,
            cancel_flag: Arc::new(Mutex::new(false)),
            current_assistant: String::new(),
            active_request: 0,
            edit_stash: None,
            think: true,
            supports_thinking: false,
            supports_vision: false,
        }
    }
}

/// The context-usage chip in the composer's status bar.
#[derive(Clone)]
struct ContextMeter {
    progress: gtk4::ProgressBar,
    label: gtk4::Label,
    button: gtk4::Button,
}

impl ContextMeter {
    fn new() -> Self {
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

    fn update(&self, limit: u32, prompt: Option<u64>, eval: Option<u64>) {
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

    fn reset(&self, limit: u32) {
        self.update(limit, None, None);
    }
}

/// The right-hand "Chat details" panel. It is hidden by default and only shown
/// by its header toggle or the context chip; there is no edge peek.
#[derive(Clone)]
struct ChatDetails {
    revealer: gtk4::Revealer,
    toggle: gtk4::ToggleButton,
    content: gtk4::Box,
    scroller: gtk4::ScrolledWindow,
}

impl ChatDetails {
    fn new() -> Self {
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

    fn show(&self) {
        self.toggle.set_active(true);
    }

    /// Expand the panel and scroll its context section into view. Used by the
    /// status-bar context chip.
    fn focus_context(&self) {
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
fn refresh_chat_details(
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
    for (row_index, (message_index, message)) in
        conversation.messages.iter().enumerate().rev().enumerate()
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
        let role = detail_text(if is_user { "User" } else { "Assistant" }, "caption");
        role.add_css_class("dim-label");
        let preview = detail_text(&message_preview(message.shown_text()), "caption");
        preview.set_ellipsize(gtk4::pango::EllipsizeMode::End);
        preview.set_max_width_chars(32);
        text.append(&role);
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

fn details_empty(details: &ChatDetails) {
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
fn set_think_chip(chip: &gtk4::Button, active: bool) {
    chip.set_opacity(if active { 1.0 } else { 0.0 });
    chip.set_can_target(active);
    chip.set_sensitive(active);
}

/// Widgets and shared state needed to enter or leave edit mode for the latest
/// user prompt.
#[derive(Clone)]
struct EditUi {
    state: Arc<Mutex<AppState>>,
    conversations: Arc<Mutex<Vec<store::Conversation>>>,
    current_id: Arc<Mutex<Option<String>>>,
    sidebar: gtk4::ListBox,
    chat: renderer::ChatRenderer,
    text_view: gtk4::TextView,
    pending: Arc<Mutex<Vec<PendingAttachment>>>,
    tray: gtk4::Box,
    scroller: gtk4::ScrolledWindow,
    meter: ContextMeter,
    details: ChatDetails,
    model_dropdown: gtk4::DropDown,
    cancel_btn: gtk4::Button,
    action_btn: gtk4::Button,
    indexer: search::Indexer,
}

/// Everything needed to load a conversation into the chat surface. Cloned
/// into the sidebar and the search dialog so both open conversations the same
/// way, including jumping to a specific message.
#[derive(Clone)]
struct ChatView {
    state: Arc<Mutex<AppState>>,
    conversations: Arc<Mutex<Vec<store::Conversation>>>,
    current_id: Arc<Mutex<Option<String>>>,
    sidebar: gtk4::ListBox,
    chat: renderer::ChatRenderer,
    model_dropdown: gtk4::DropDown,
    think_action: gtk4::gio::SimpleAction,
    think_chip: gtk4::Button,
    meter: ContextMeter,
    pending: Arc<Mutex<Vec<PendingAttachment>>>,
    tray: gtk4::Box,
    scroller: gtk4::ScrolledWindow,
    details: ChatDetails,
    edit_ui: EditUi,
}

impl ChatView {
    /// Loads the conversation with `id`, if it still exists, and highlights it
    /// in the sidebar.
    fn open(&self, id: &str, scroll_to: Option<usize>) {
        let conversation = {
            let items = self.conversations.lock().unwrap();
            match items.iter().find(|conversation| conversation.id == id) {
                Some(conversation) => conversation.clone(),
                None => return,
            }
        };
        self.open_conversation(&conversation, scroll_to);
        select_sidebar_row(&self.sidebar, &self.conversations, id);
    }

    /// Replaces the in-memory history with a stored conversation and re-renders
    /// it. Refuses to interrupt an answer that is still streaming.
    fn open_conversation(&self, conversation: &store::Conversation, scroll_to: Option<usize>) {
        // Leaving edit mode restores the held exchange before switching away.
        cancel_edit(&self.edit_ui);
        if self
            .state
            .lock()
            .map(|state| state.is_generating)
            .unwrap_or(false)
        {
            return;
        }
        if let Some(model_name) = &conversation.model {
            select_model(&self.model_dropdown, model_name);
        }
        let history: Vec<store::StoredMessage> = conversation.messages.clone();
        {
            let mut state = self.state.lock().unwrap();
            state.messages = history.clone();
            state.current_assistant.clear();
            state.think = conversation.think;
        }
        self.think_action
            .set_state(&gtk4::glib::Variant::from(conversation.think));
        set_think_chip(&self.think_chip, conversation.think);

        self.pending.lock().unwrap().clear();
        refresh_attachment_tray(&self.tray, &self.scroller, &self.pending);
        replay_history(&self.chat, &conversation.id, &history);
        let limit = self
            .state
            .lock()
            .map(|state| state.num_ctx)
            .unwrap_or(settings::DEFAULT_NUM_CTX);
        self.meter.reset(limit);
        *self.current_id.lock().unwrap() = Some(conversation.id.clone());
        refresh_chat_details(
            &self.details,
            &self.state,
            &self.conversations,
            &self.current_id,
            &self.model_dropdown,
            &self.chat,
        );
        if let Some(index) = scroll_to {
            self.chat.scroll_to_message(index);
        }
    }
}

fn main() {
    let app = adw::Application::builder()
        .application_id("io.github.chi1180.Maimakterion")
        .build();

    app.connect_activate(build_ui);

    app.run();
}
fn build_ui(app: &adw::Application) {
    let css_provider = gtk4::CssProvider::new();
    css_provider.load_from_string(
        r#"
        .composer {
            background-color: @theme_base_color;
            border: 1px solid @borders;
            border-radius: 20px;
            padding: 6px 8px;
        }
        .composer:focus-within {
            border-color: @theme_selected_bg_color;
            border-width: 2px;
            padding: 5px 7px;
        }
        .pill-button {
            border-radius: 9999px;
            min-width: 36px;
            min-height: 36px;
            padding: 0;
        }
        .round-button {
            border-radius: 9999px;
            min-width: 36px;
            min-height: 36px;
            padding: 0;
        }
        .model-pill {
            border-radius: 9999px;
            padding-left: 12px;
            padding-right: 12px;
        }
        .attachment-chip {
            background-color: @theme_base_color;
            border: 1px solid @borders;
            border-radius: 10px;
            padding: 3px 5px;
        }
        .attachment-chip picture {
            border-radius: 6px;
        }
        .status-bar {
            padding: 0 4px;
        }
        .sidebar-root {
            background-color: @sidebar_bg_color;
        }
        .sidebar-root headerbar.flat {
            background: none;
            box-shadow: none;
        }
        .chat-webview {
            background-color: transparent;
        }
        .chip {
            border-radius: 9999px;
            min-height: 26px;
            padding: 0 10px;
        }
        .think-chip {
            background-color: @accent_bg_color;
            color: @accent_fg_color;
            border: none;
        }
        .think-chip:hover {
            background-color: shade(@accent_bg_color, 1.08);
        }
        .context-chip {
            border-radius: 9999px;
            padding: 2px 10px;
            min-height: 26px;
        }
        .context-progress {
            min-height: 6px;
            min-width: 72px;
            border-radius: 9999px;
        }
        .context-progress trough {
            min-height: 6px;
            border-radius: 9999px;
        }
        .context-progress progress {
            min-height: 6px;
            border-radius: 9999px;
            background-color: @accent_bg_color;
        }
        .context-progress.warn progress {
            background-color: @warning_bg_color;
        }
        .context-progress.danger progress {
            background-color: @error_bg_color;
        }
        .detail-stat {
            background-color: alpha(@theme_fg_color, 0.07);
            border-radius: 12px;
            padding: 10px 12px;
        }
        .detail-card {
            background-color: alpha(@theme_fg_color, 0.055);
            border-radius: 12px;
            padding: 10px 14px;
        }
        .detail-bar trough {
            min-height: 5px;
            border-radius: 9999px;
            background-color: alpha(@theme_fg_color, 0.12);
        }
        .detail-bar progress {
            min-height: 5px;
            border-radius: 9999px;
            background-color: @accent_bg_color;
        }
        .detail-chevron {
            min-width: 26px;
            min-height: 26px;
            padding: 0;
        }
        .detail-separator {
            min-height: 1px;
            background-color: alpha(@theme_fg_color, 0.1);
        }
        .detail-stat-icon {
            color: @accent_color;
        }
        .chat-details-panel {
            background-color: @sidebar_bg_color;
            border-left: 1px solid @borders;
        }
        .context-section {
            padding: 8px;
            margin: -8px;
            border-radius: 14px;
            transition: background-color 300ms ease;
        }
        .context-section.context-flash {
            background-color: alpha(@accent_bg_color, 0.18);
        }
        .context-graph {
            margin-top: 2px;
            margin-bottom: 6px;
        }
        .context-swatch {
            font-size: 12px;
            min-width: 14px;
        }
        .context-swatch-user {
            color: #3584e4;
        }
        .context-swatch-assistant {
            color: #9141ac;
        }
        .context-swatch-free {
            color: alpha(@theme_fg_color, 0.35);
        }
        .sidebar-list row {
            min-height: 30px;
        }
        .sidebar-list row label.title {
            font-size: 0.93em;
        }
        .sidebar-actions-button {
            min-width: 26px;
            min-height: 26px;
            padding: 0;
            border-radius: 7px;
        }
        .sidebar-section-row {
            background: none;
        }
        .sidebar-section-row:hover {
            background: none;
        }
        .sidebar-section-row button {
            min-height: 22px;
            padding: 2px 6px;
            border-radius: 6px;
        }
        .sidebar-section-label {
            font-size: 0.72em;
            font-weight: 700;
            letter-spacing: 0.06em;
        }
        .search-score {
            font-feature-settings: "tnum";
            border-radius: 9999px;
            padding: 1px 8px;
            background-color: alpha(@theme_fg_color, 0.08);
        }
        .search-score.high {
            background-color: alpha(@accent_bg_color, 0.25);
            color: @accent_color;
        }
        "#,
    );
    if let Some(display) = gtk4::gdk::Display::default() {
        gtk4::style_context_add_provider_for_display(
            &display,
            &css_provider,
            gtk4::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );
    }

    let config = Arc::new(Mutex::new(settings::load()));
    let state = Arc::new(Mutex::new(AppState::new(&config.lock().unwrap())));
    let conversations = Arc::new(Mutex::new(store::load_all()));
    let current_id: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
    let (tx, rx) = async_channel::unbounded::<UiEvent>();

    // Semantic search runs on its own worker thread so neither embedding nor
    // SQLite ever touches the GTK main thread.
    let (index_events_tx, index_events_rx) = async_channel::unbounded::<search::IndexEvent>();
    let indexer = search::Indexer::spawn(
        search::database_path(),
        store::directory(),
        state.lock().unwrap().ollama_url.clone(),
        index_events_tx,
    );

    // The Preferences "Rebuild index" row mirrors the worker's progress. The
    // widgets only exist while the dialog is open, so they are held weakly by
    // the event loop below.
    let index_prefs_row: Rc<RefCell<Option<adw::ActionRow>>> = Rc::new(RefCell::new(None));
    let index_prefs_button: Rc<RefCell<Option<gtk4::Button>>> = Rc::new(RefCell::new(None));
    {
        let row = index_prefs_row.clone();
        let button = index_prefs_button.clone();
        gtk4::glib::spawn_future_local(async move {
            while let Ok(event) = index_events_rx.recv().await {
                let (subtitle, sensitive) = match event {
                    search::IndexEvent::Progress { done, total } => {
                        (format!("Indexing {done} of {total}…"), false)
                    }
                    search::IndexEvent::Finished { indexed, failed } => {
                        let mut text = format!("{indexed} conversation(s) indexed");
                        if failed > 0 {
                            text.push_str(&format!(", {failed} failed"));
                        }
                        (text, true)
                    }
                    search::IndexEvent::Failed(error) => {
                        eprintln!("search: {error}");
                        (error, true)
                    }
                };
                if let Some(row) = row.borrow().as_ref() {
                    row.set_subtitle(&subtitle);
                }
                if let Some(button) = button.borrow().as_ref() {
                    button.set_sensitive(sensitive);
                }
            }
        });
    }

    let window = adw::ApplicationWindow::builder()
        .application(app)
        .title("Maimakterion")
        .default_width(1100)
        .default_height(720)
        .build();

    let toolbar_view = adw::ToolbarView::new();
    let header = adw::HeaderBar::new();
    header.set_title_widget(Some(&adw::WindowTitle::new("Maimakterion", "Chat")));

    let new_chat_btn = gtk4::Button::from_icon_name("list-add-symbolic");
    new_chat_btn.set_tooltip_text(Some("New chat"));
    header.pack_start(&new_chat_btn);

    let search_btn = gtk4::Button::from_icon_name("edit-find-symbolic");
    search_btn.set_tooltip_text(Some("Search conversations (Ctrl+Shift+F)"));
    header.pack_start(&search_btn);

    let menu_btn = gtk4::MenuButton::new();
    menu_btn.set_icon_name("open-menu-symbolic");
    {
        let menu = gtk4::gio::Menu::new();
        let conversation_menu = gtk4::gio::Menu::new();
        conversation_menu.append(Some("Rename Conversation"), Some("win.rename-conversation"));
        conversation_menu.append(Some("Delete Conversation"), Some("win.delete-conversation"));
        menu.append_section(None, &conversation_menu);
        let app_menu = gtk4::gio::Menu::new();
        app_menu.append(Some("Search Conversations…"), Some("win.search"));
        app_menu.append(Some("Preferences…"), Some("win.preferences"));
        menu.append_section(None, &app_menu);
        menu_btn.set_menu_model(Some(&menu));
    }
    header.pack_end(&menu_btn);

    // Right-hand details panel. Its toggle lives in the main header so it is
    // reachable from every conversation state.
    let chat_details = ChatDetails::new();
    header.pack_end(&chat_details.toggle);

    toolbar_view.add_top_bar(&header);

    let split = adw::OverlaySplitView::new();
    split.set_sidebar_width_fraction(0.28);
    split.set_min_sidebar_width(220.0);
    split.set_max_sidebar_width(420.0);

    // One toggle can hide the conversation list and bring it back.
    let sidebar_toggle = gtk4::ToggleButton::new();
    sidebar_toggle.set_icon_name("sidebar-show-symbolic");
    sidebar_toggle.add_css_class("flat");
    sidebar_toggle.set_active(true);
    sidebar_toggle.set_tooltip_text(Some("Show or hide the conversation list"));
    header.pack_start(&sidebar_toggle);
    {
        let split = split.clone();
        sidebar_toggle.connect_toggled(move |toggle| {
            split.set_show_sidebar(toggle.is_active());
        });
    }
    {
        let toggle = sidebar_toggle.clone();
        split.connect_show_sidebar_notify(move |split| {
            let shown = split.shows_sidebar();
            if toggle.is_active() != shown {
                toggle.set_active(shown);
            }
        });
    }

    let sidebar_box = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    sidebar_box.add_css_class("sidebar-root");
    let sidebar_header = adw::HeaderBar::new();
    sidebar_header.add_css_class("flat");
    sidebar_header.set_show_end_title_buttons(false);
    sidebar_header.set_show_start_title_buttons(false);
    sidebar_header.set_title_widget(Some(&adw::WindowTitle::new("Conversations", "")));

    let search_toggle = gtk4::ToggleButton::new();
    search_toggle.set_icon_name("system-search-symbolic");
    search_toggle.add_css_class("flat");
    search_toggle.set_tooltip_text(Some("Search conversations"));
    sidebar_header.pack_end(&search_toggle);
    sidebar_box.append(&sidebar_header);

    let search_bar = gtk4::SearchBar::new();
    search_bar.set_show_close_button(true);
    search_bar.set_margin_start(8);
    search_bar.set_margin_end(8);
    let search_entry = gtk4::SearchEntry::new();
    search_entry.set_placeholder_text(Some("Search conversations"));
    search_bar.connect_entry(&search_entry);
    search_bar.set_child(Some(&search_entry));
    sidebar_box.append(&search_bar);

    let sidebar_list = gtk4::ListBox::new();
    sidebar_list.add_css_class("navigation-sidebar");
    sidebar_list.add_css_class("sidebar-list");
    sidebar_list.set_selection_mode(gtk4::SelectionMode::Single);
    {
        let entry = search_entry.clone();
        sidebar_list.set_filter_func(move |row| {
            // Section labels disappear while searching so matches are shown
            // as a flat list.
            if row.has_css_class("sidebar-section-row") {
                return entry.text().is_empty();
            }
            if row.has_css_class("pinned-row")
                && entry.text().is_empty()
                && !PINNED_EXPANDED.load(std::sync::atomic::Ordering::Relaxed)
            {
                return false;
            }
            let query = entry.text().to_lowercase();
            if query.is_empty() {
                return true;
            }
            let Ok(action_row) = row.clone().downcast::<adw::ActionRow>() else {
                return false;
            };
            action_row.title().to_lowercase().contains(&query)
        });
    }
    {
        let list = sidebar_list.clone();
        search_entry.connect_search_changed(move |_| list.invalidate_filter());
    }
    {
        let bar = search_bar.clone();
        let entry = search_entry.clone();
        search_toggle.connect_toggled(move |toggle| {
            bar.set_search_mode(toggle.is_active());
            if toggle.is_active() {
                entry.grab_focus();
            }
        });
    }
    {
        let toggle = search_toggle.clone();
        let entry = search_entry.clone();
        let list = sidebar_list.clone();
        search_bar.connect_search_mode_enabled_notify(move |bar| {
            let mode = bar.is_search_mode();
            if toggle.is_active() != mode {
                toggle.set_active(mode);
            }
            if !mode {
                entry.set_text("");
                list.invalidate_filter();
            }
        });
    }

    refresh_sidebar(&sidebar_list, &conversations, &current_id);
    let scrolled_sidebar = gtk4::ScrolledWindow::new();
    scrolled_sidebar.set_child(Some(&sidebar_list));
    scrolled_sidebar.set_vexpand(true);
    scrolled_sidebar.set_margin_top(6);
    scrolled_sidebar.set_margin_bottom(10);
    scrolled_sidebar.set_margin_start(8);
    scrolled_sidebar.set_margin_end(8);
    sidebar_box.append(&scrolled_sidebar);
    split.set_sidebar(Some(&sidebar_box));

    let content_box = gtk4::Box::new(gtk4::Orientation::Vertical, 0);

    // Message log: rendered by WebKit so Markdown, math and code get full
    // fidelity. Clipboard and message-action requests are forwarded to the
    // native UI through the same event channel as chat streaming.
    let tx_renderer = tx.clone();
    let chat = renderer::ChatRenderer::new(move |event| {
        let _ = tx_renderer.send_blocking(UiEvent::Renderer(event));
    });
    chat.widget().set_vexpand(true);
    chat.widget().set_hexpand(true);
    chat.widget().add_css_class("chat-webview");
    content_box.append(chat.widget());

    // Which timing details sit under each answer.
    {
        let config = config.lock().unwrap();
        chat.set_response_display(
            config.show_generation_time,
            config.show_first_token_time,
            config.show_generation_speed,
        );
    }

    // Follow the system light/dark preference and font settings.
    let style_manager = adw::StyleManager::default();
    chat.set_dark(style_manager.is_dark());
    {
        let chat = chat.clone();
        style_manager.connect_dark_notify(move |manager| chat.set_dark(manager.is_dark()));
    }
    if let Some(settings) = gtk4::Settings::default() {
        push_font(&chat, &settings);
        let chat = chat.clone();
        settings.connect_gtk_font_name_notify(move |settings| push_font(&chat, settings));
    }

    // Development aid: `MAIMAKTERION_DEMO=1` fills the log with a corpus that
    // exercises the renderer without talking to a model.
    #[cfg(debug_assertions)]
    if std::env::var_os("MAIMAKTERION_DEMO").is_some() {
        chat.add_user("Render the Markdown, math, and code checks.", 0);
        chat.begin_assistant(1);
        chat.append_thinking(
            "The user wants a visual check of the renderer.\n\n\
             I should cover **Markdown**, inline math like $e^{i\\pi} + 1 = 0$, \
             and at least one fenced code block. Let me assemble the corpus.",
        );
        chat.append_delta(include_str!("../renderer/demo.md"));
        chat.finish_assistant();
    }

    let input_outer = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
    input_outer.set_margin_top(8);

    // Pending attachments are shown above the composer and cleared on send.
    let pending: Arc<Mutex<Vec<PendingAttachment>>> = Arc::new(Mutex::new(Vec::new()));
    let attachment_tray = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    attachment_tray.set_margin_start(2);
    attachment_tray.set_margin_end(2);
    let attachment_scroller = gtk4::ScrolledWindow::new();
    attachment_scroller.set_policy(gtk4::PolicyType::Automatic, gtk4::PolicyType::Never);
    attachment_scroller.set_propagate_natural_height(true);
    attachment_scroller.set_child(Some(&attachment_tray));
    attachment_scroller.set_visible(false);
    input_outer.append(&attachment_scroller);

    let composer = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    composer.add_css_class("composer");

    let composer_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
    composer_row.set_margin_top(2);
    composer_row.set_margin_bottom(2);
    composer_row.set_margin_start(2);
    composer_row.set_margin_end(2);

    // Left edge: one menu for files and thinking mode.
    let add_menu_btn = gtk4::MenuButton::new();
    add_menu_btn.set_icon_name("list-add-symbolic");
    add_menu_btn.set_tooltip_text(Some("Add a file or toggle thinking"));
    add_menu_btn.add_css_class("flat");
    add_menu_btn.add_css_class("round-button");
    add_menu_btn.set_valign(gtk4::Align::End);
    add_menu_btn.set_margin_bottom(2);
    {
        let menu = gtk4::gio::Menu::new();
        let file_section = gtk4::gio::Menu::new();
        file_section.append(Some("Add file…"), Some("win.add-file"));
        menu.append_section(None, &file_section);
        let mode_section = gtk4::gio::Menu::new();
        mode_section.append(Some("Thinking mode"), Some("win.thinking"));
        menu.append_section(None, &mode_section);
        add_menu_btn.set_menu_model(Some(&menu));
    }
    composer_row.append(&add_menu_btn);

    // Centre: the message field, which grows with wrapped text.
    let text_view = gtk4::TextView::new();
    text_view.set_wrap_mode(gtk4::WrapMode::WordChar);
    text_view.set_accepts_tab(false);
    text_view.set_hexpand(true);
    text_view.set_top_margin(4);
    text_view.set_bottom_margin(4);
    text_view.set_left_margin(6);
    text_view.set_right_margin(6);

    let entry_scrolled = gtk4::ScrolledWindow::new();
    entry_scrolled.set_min_content_height(44);
    entry_scrolled.set_max_content_height(220);
    entry_scrolled.set_propagate_natural_height(true);
    entry_scrolled.set_policy(gtk4::PolicyType::Never, gtk4::PolicyType::Automatic);
    entry_scrolled.set_hexpand(true);
    entry_scrolled.set_child(Some(&text_view));
    composer_row.append(&entry_scrolled);

    // Right edge: model and send/stop.
    let model_dropdown = gtk4::DropDown::from_strings(&["Loading models..."]);
    model_dropdown.add_css_class("model-pill");
    model_dropdown.set_tooltip_text(Some("Select model"));
    model_dropdown.set_sensitive(false);
    model_dropdown.set_valign(gtk4::Align::End);
    model_dropdown.set_margin_bottom(2);
    composer_row.append(&model_dropdown);

    let action_btn = gtk4::Button::from_icon_name("mail-send-symbolic");
    action_btn.set_tooltip_text(Some("Send message"));
    action_btn.add_css_class("suggested-action");
    action_btn.add_css_class("pill-button");
    action_btn.set_valign(gtk4::Align::End);
    action_btn.set_margin_bottom(2);

    // Shown only while the latest prompt is being edited. It drops the
    // composer changes and restores the held user message and answer.
    let cancel_btn = gtk4::Button::with_label("Cancel");
    cancel_btn.set_tooltip_text(Some("Cancel editing and restore the last exchange"));
    cancel_btn.add_css_class("flat");
    cancel_btn.set_valign(gtk4::Align::End);
    cancel_btn.set_margin_bottom(2);
    cancel_btn.set_visible(false);
    composer_row.append(&cancel_btn);
    composer_row.append(&action_btn);

    composer.append(&composer_row);
    input_outer.append(&composer);

    // Status bar: context usage with the thinking chip on its trailing edge,
    // then the keyboard hint.
    let status_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    status_row.add_css_class("status-bar");
    status_row.set_margin_start(6);
    status_row.set_margin_end(6);

    let context_meter = ContextMeter::new();
    status_row.append(&context_meter.button);

    let think_chip = gtk4::Button::with_label("Thinking");
    think_chip.add_css_class("chip");
    think_chip.add_css_class("think-chip");
    think_chip.set_tooltip_text(Some("Thinking mode is on. Click to turn it off."));
    set_think_chip(&think_chip, false);
    status_row.append(&think_chip);

    let status_spacer = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
    status_spacer.set_hexpand(true);
    status_row.append(&status_spacer);

    let hint_label = gtk4::Label::new(Some("Enter to send · Shift+Enter for newline"));
    hint_label.add_css_class("dim-label");
    hint_label.add_css_class("caption");
    hint_label.set_halign(gtk4::Align::End);
    status_row.append(&hint_label);
    input_outer.append(&status_row);

    let edit_ui = EditUi {
        state: state.clone(),
        conversations: conversations.clone(),
        current_id: current_id.clone(),
        sidebar: sidebar_list.clone(),
        chat: chat.clone(),
        text_view: text_view.clone(),
        pending: pending.clone(),
        tray: attachment_tray.clone(),
        scroller: attachment_scroller.clone(),
        meter: context_meter.clone(),
        details: chat_details.clone(),
        model_dropdown: model_dropdown.clone(),
        cancel_btn: cancel_btn.clone(),
        action_btn: action_btn.clone(),
        indexer: indexer.clone(),
    };
    {
        let edit_ui_cancel = edit_ui.clone();
        cancel_btn.connect_clicked(move |_| {
            cancel_edit(&edit_ui_cancel);
        });
    }

    // Enter to send, Shift+Enter for newline, Ctrl+V attaches a clipboard image
    // instead of pasting pixels into the text field.
    let key_controller = gtk4::EventControllerKey::new();
    {
        let action_btn_kc = action_btn.clone();
        let state_kc = state.clone();
        let pending_kc = pending.clone();
        let tray_kc = attachment_tray.clone();
        let scroller_kc = attachment_scroller.clone();
        let window_kc = window.clone();
        key_controller.connect_key_pressed(move |_, key, _code, modifier| {
            if key == gtk4::gdk::Key::v && modifier.contains(gtk4::gdk::ModifierType::CONTROL_MASK)
            {
                if let Some(clipboard) =
                    gtk4::gdk::Display::default().map(|display| display.clipboard())
                {
                    let formats = clipboard.formats();
                    // Prefer normal text paste when the clipboard also carries
                    // text; only attach when it is a pure image.
                    if formats.contains_type(gtk4::gdk::Texture::static_type())
                        && !formats.contains_type(gtk4::glib::types::Type::STRING)
                        && !formats.contain_mime_type("text/plain")
                    {
                        let pending = pending_kc.clone();
                        let tray = tray_kc.clone();
                        let scroller = scroller_kc.clone();
                        let window = window_kc.clone();
                        let texture = clipboard.read_texture_future();
                        gtk4::glib::spawn_future_local(async move {
                            if let Ok(Some(texture)) = texture.await {
                                let bytes = texture.save_to_png_bytes().as_ref().to_vec();
                                let attachment = PendingAttachment::image(
                                    "Pasted image".to_string(),
                                    bytes,
                                    texture,
                                    "png".to_string(),
                                );
                                add_pending(&window, &pending, &tray, &scroller, attachment);
                            }
                        });
                        return gtk4::glib::Propagation::Stop;
                    }
                }
            }
            if key == gtk4::gdk::Key::Return || key == gtk4::gdk::Key::KP_Enter {
                if modifier.contains(gtk4::gdk::ModifierType::SHIFT_MASK) {
                    return gtk4::glib::Propagation::Proceed;
                }
                let is_generating = state_kc.lock().map(|s| s.is_generating).unwrap_or(false);
                if !is_generating {
                    action_btn_kc.emit_clicked();
                }
                return gtk4::glib::Propagation::Stop;
            }
            gtk4::glib::Propagation::Proceed
        });
    }
    text_view.add_controller(key_controller);

    // The last answer's orb mirrors the composer: "listening" while the field
    // has text, "idle" once it is empty.
    {
        let chat_composer = chat.clone();
        text_view.buffer().connect_changed(move |buffer| {
            let state = if buffer.char_count() == 0 {
                "idle"
            } else {
                "listening"
            };
            chat_composer.set_composer_state(state);
        });
    }

    // File picker for images and text files, exposed through the "+" menu.
    let add_file_action = gtk4::gio::SimpleAction::new("add-file", None);
    {
        let window = window.clone();
        let pending = pending.clone();
        let tray = attachment_tray.clone();
        let scroller = attachment_scroller.clone();
        add_file_action.connect_activate(move |_, _| {
            pick_attachments(&window, &pending, &tray, &scroller);
        });
    }
    window.add_action(&add_file_action);

    // Drag and drop: files from a file manager, or an image dragged from
    // another application.
    {
        let window_files = window.clone();
        let pending_files = pending.clone();
        let tray_files = attachment_tray.clone();
        let scroller_files = attachment_scroller.clone();
        let files_target = gtk4::DropTarget::new(
            gtk4::gdk::FileList::static_type(),
            gtk4::gdk::DragAction::COPY,
        );
        files_target.connect_drop(move |_, value, _x, _y| {
            let Ok(files) = value.get::<gtk4::gdk::FileList>() else {
                return false;
            };
            // `connect_drop` is an `Fn`, so make fresh handles per drop.
            let window = window_files.clone();
            let pending = pending_files.clone();
            let tray = tray_files.clone();
            let scroller = scroller_files.clone();
            let mut error = None;
            for file in files.files() {
                match pending_from_file(&file) {
                    Ok(attachment) => add_pending(&window, &pending, &tray, &scroller, attachment),
                    Err(message) => error = Some(message),
                }
            }
            if let Some(message) = error {
                show_attachment_error(&window, &message);
            }
            true
        });
        text_view.add_controller(files_target);

        let window_texture = window.clone();
        let pending_texture = pending.clone();
        let tray_texture = attachment_tray.clone();
        let scroller_texture = attachment_scroller.clone();
        let texture_target = gtk4::DropTarget::new(
            gtk4::gdk::Texture::static_type(),
            gtk4::gdk::DragAction::COPY,
        );
        texture_target.connect_drop(move |_, value, _x, _y| {
            let Ok(texture) = value.get::<gtk4::gdk::Texture>() else {
                return false;
            };
            let window = window_texture.clone();
            let pending = pending_texture.clone();
            let tray = tray_texture.clone();
            let scroller = scroller_texture.clone();
            let bytes = texture.save_to_png_bytes().as_ref().to_vec();
            let attachment = PendingAttachment::image(
                "Dropped image".to_string(),
                bytes,
                texture,
                "png".to_string(),
            );
            add_pending(&window, &pending, &tray, &scroller, attachment);
            true
        });
        text_view.add_controller(texture_target);
    }

    // Thinking is a stateful action shared by the "+" menu and the status chip.
    let think_action =
        gtk4::gio::SimpleAction::new_stateful("thinking", None, &gtk4::glib::Variant::from(true));
    {
        let state = state.clone();
        let chip = think_chip.clone();
        think_action.connect_change_state(move |action, value| {
            let active = value.and_then(|value| value.get::<bool>()).unwrap_or(false);
            action.set_state(&gtk4::glib::Variant::from(active));
            if let Ok(mut state) = state.lock() {
                state.think = active;
            }
            set_think_chip(&chip, active);
        });
    }
    window.add_action(&think_action);
    // Stay disabled until the selected model reports its capabilities.
    think_action.set_enabled(false);
    {
        let action = think_action.clone();
        think_chip.connect_clicked(move |_| {
            action.change_state(&gtk4::glib::Variant::from(false));
        });
    }

    let ctx_limit = state
        .lock()
        .map(|state| state.num_ctx)
        .unwrap_or(settings::DEFAULT_NUM_CTX);
    context_meter.reset(ctx_limit);
    {
        let details = chat_details.clone();
        let state = state.clone();
        let conversations = conversations.clone();
        let current_id = current_id.clone();
        let model_dropdown = model_dropdown.clone();
        let chat = chat.clone();
        context_meter.button.connect_clicked(move |_| {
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
        let details = chat_details.clone();
        let state = state.clone();
        let conversations = conversations.clone();
        let current_id = current_id.clone();
        let model_dropdown = model_dropdown.clone();
        let chat = chat.clone();
        chat_details.toggle.connect_toggled(move |toggle| {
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

    // Ask Ollama which capabilities the selected model has whenever the
    // selection changes; the thinking action follows the answer.
    {
        let tx_caps = tx.clone();
        let state_caps = state.clone();
        let think_action_caps = think_action.clone();
        let think_chip_caps = think_chip.clone();
        model_dropdown.connect_selected_notify(move |dropdown| {
            if let Ok(mut state) = state_caps.lock() {
                state.supports_thinking = false;
                state.supports_vision = false;
            }
            think_action_caps.set_enabled(false);
            set_think_chip(&think_chip_caps, false);
            let Some(model) = selected_model(dropdown) else {
                return;
            };
            let url = {
                let state = state_caps.lock().unwrap();
                state.ollama_url.clone()
            };
            request_capabilities(tx_caps.clone(), url, model);
        });
    }

    // Center the composer on the same 860px column the message log uses.
    let input_clamp = adw::Clamp::new();
    input_clamp.set_maximum_size(860);
    input_clamp.set_tightening_threshold(700);
    input_clamp.set_hexpand(true);
    input_clamp.set_margin_bottom(14);
    input_clamp.set_margin_start(12);
    input_clamp.set_margin_end(12);
    input_clamp.set_child(Some(&input_outer));

    // New chat clears the in-memory conversation and the rendered log. The
    // action is also reachable from Ctrl+N.
    let new_chat_action = gtk4::gio::SimpleAction::new("new-chat", None);
    {
        let state_new = state.clone();
        let chat_new = chat.clone();
        let current_id_new = current_id.clone();
        let sidebar_new = sidebar_list.clone();
        let think_action_new = think_action.clone();
        let think_chip_new = think_chip.clone();
        let meter_new = context_meter.clone();
        let pending_new = pending.clone();
        let tray_new = attachment_tray.clone();
        let scroller_new = attachment_scroller.clone();
        let details_new = chat_details.clone();
        let model_new = model_dropdown.clone();
        let conversations_new = conversations.clone();
        let edit_ui_new = edit_ui.clone();
        new_chat_action.connect_activate(move |_, _| {
            // Leaving edit mode for a fresh chat restores the held exchange.
            cancel_edit(&edit_ui_new);
            let mut state = match state_new.lock() {
                Ok(state) => state,
                Err(_) => return,
            };
            if state.is_generating {
                return;
            }
            state.messages.clear();
            state.current_assistant.clear();
            let thinking_supported = state.supports_thinking;
            state.think = thinking_supported;
            let limit = state.num_ctx;
            drop(state);
            *current_id_new.lock().unwrap() = None;
            pending_new.lock().unwrap().clear();
            refresh_attachment_tray(&tray_new, &scroller_new, &pending_new);
            chat_new.reset();
            meter_new.reset(limit);
            sidebar_new.unselect_all();
            think_action_new.set_state(&gtk4::glib::Variant::from(thinking_supported));
            set_think_chip(&think_chip_new, thinking_supported);
            refresh_chat_details(
                &details_new,
                &state_new,
                &conversations_new,
                &current_id_new,
                &model_new,
                &chat_new,
            );
        });
    }
    window.add_action(&new_chat_action);
    {
        let action = new_chat_action.clone();
        new_chat_btn.connect_clicked(move |_| action.activate(None));
    }

    // Everything needed to open a conversation from anywhere. The sidebar and
    // the search dialog share it so both load history the same way.
    let view = ChatView {
        state: state.clone(),
        conversations: conversations.clone(),
        current_id: current_id.clone(),
        sidebar: sidebar_list.clone(),
        chat: chat.clone(),
        model_dropdown: model_dropdown.clone(),
        think_action: think_action.clone(),
        think_chip: think_chip.clone(),
        meter: context_meter.clone(),
        pending: pending.clone(),
        tray: attachment_tray.clone(),
        scroller: attachment_scroller.clone(),
        details: chat_details.clone(),
        edit_ui: edit_ui.clone(),
    };

    // AdwActionRow consumes its own clicks, so ListBox never emits
    // row-activated. Selection still changes on click, which is enough to
    // load a conversation; the current-id guard keeps programmatic
    // re-selection (after a sidebar refresh) from reloading it.
    {
        let view = view.clone();
        sidebar_list.connect_row_selected(move |list, row| {
            let Some(row) = row else {
                return;
            };
            // Section labels are not selectable, so they never reach this
            // point. `row_position` counts only selectable rows, which keeps
            // the position aligned with the conversations vector even while
            // search or the collapsed Pinned section hides rows.
            let Some(index) = row_position(list, row) else {
                return;
            };
            let conversation = {
                let items = view.conversations.lock().unwrap();
                match items.get(index) {
                    Some(conversation) => conversation.clone(),
                    None => return,
                }
            };
            if view.current_id.lock().unwrap().as_deref() == Some(conversation.id.as_str()) {
                return;
            }
            view.open_conversation(&conversation, None);
            list.select_row(Some(row));
        });
    }

    // Rename and delete are also reachable from the header menu, where they
    // act on the selected conversation.
    let rename_action = gtk4::gio::SimpleAction::new("rename-conversation", None);
    {
        let conversations = conversations.clone();
        let current_id = current_id.clone();
        let sidebar = sidebar_list.clone();
        let window = window.clone();
        rename_action.connect_activate(move |_, _| {
            let Some(id) = current_id.lock().unwrap().clone() else {
                return;
            };
            rename_conversation_ui(&window, &conversations, &current_id, &sidebar, id);
        });
    }
    window.add_action(&rename_action);

    let delete_action = gtk4::gio::SimpleAction::new("delete-conversation", None);
    {
        let conversations = conversations.clone();
        let current_id = current_id.clone();
        let state_delete = state.clone();
        let chat_delete = chat.clone();
        let sidebar = sidebar_list.clone();
        let meter_delete = context_meter.clone();
        let pending_delete = pending.clone();
        let tray_delete = attachment_tray.clone();
        let scroller_delete = attachment_scroller.clone();
        let details_delete = chat_details.clone();
        let model_delete = model_dropdown.clone();
        let window = window.clone();
        let indexer = indexer.clone();
        let edit_ui_delete = edit_ui.clone();
        delete_action.connect_activate(move |_, _| {
            let Some(id) = current_id.lock().unwrap().clone() else {
                return;
            };
            cancel_edit_for(&edit_ui_delete, &id);
            delete_conversation_ui(
                &window,
                &state_delete,
                &conversations,
                &current_id,
                &sidebar,
                &chat_delete,
                &meter_delete,
                &pending_delete,
                &tray_delete,
                &scroller_delete,
                &details_delete,
                &model_delete,
                &indexer,
                id,
            );
        });
    }
    window.add_action(&delete_action);

    // Per-row sidebar actions. The conversation id is the action parameter.
    let download_md_action =
        gtk4::gio::SimpleAction::new("sidebar-download-md", Some(gtk4::glib::VariantTy::STRING));
    {
        let conversations = conversations.clone();
        let window = window.clone();
        download_md_action.connect_activate(move |_, parameter| {
            let Some(id) = parameter.and_then(|parameter| parameter.str()) else {
                return;
            };
            download_conversation(&window, &conversations, id, DownloadFormat::Markdown);
        });
    }
    window.add_action(&download_md_action);

    let download_json_action =
        gtk4::gio::SimpleAction::new("sidebar-download-json", Some(gtk4::glib::VariantTy::STRING));
    {
        let conversations = conversations.clone();
        let window = window.clone();
        download_json_action.connect_activate(move |_, parameter| {
            let Some(id) = parameter.and_then(|parameter| parameter.str()) else {
                return;
            };
            download_conversation(&window, &conversations, id, DownloadFormat::Json);
        });
    }
    window.add_action(&download_json_action);

    let pin_action =
        gtk4::gio::SimpleAction::new("sidebar-pin", Some(gtk4::glib::VariantTy::STRING));
    {
        let conversations = conversations.clone();
        let current_id = current_id.clone();
        let sidebar = sidebar_list.clone();
        pin_action.connect_activate(move |_, parameter| {
            let Some(id) = parameter.and_then(|parameter| parameter.str()) else {
                return;
            };
            {
                let mut items = conversations.lock().unwrap();
                if let Some(conversation) =
                    items.iter_mut().find(|conversation| conversation.id == id)
                {
                    conversation.pinned = !conversation.pinned;
                    let _ = store::save(conversation);
                }
            }
            refresh_sidebar(&sidebar, &conversations, &current_id);
        });
    }
    window.add_action(&pin_action);

    let sidebar_rename_action =
        gtk4::gio::SimpleAction::new("sidebar-rename", Some(gtk4::glib::VariantTy::STRING));
    {
        let conversations = conversations.clone();
        let current_id = current_id.clone();
        let sidebar = sidebar_list.clone();
        let window = window.clone();
        sidebar_rename_action.connect_activate(move |_, parameter| {
            let Some(id) = parameter.and_then(|parameter| parameter.str()) else {
                return;
            };
            rename_conversation_ui(
                &window,
                &conversations,
                &current_id,
                &sidebar,
                id.to_string(),
            );
        });
    }
    window.add_action(&sidebar_rename_action);

    let sidebar_delete_action =
        gtk4::gio::SimpleAction::new("sidebar-delete", Some(gtk4::glib::VariantTy::STRING));
    {
        let conversations = conversations.clone();
        let current_id = current_id.clone();
        let state = state.clone();
        let chat = chat.clone();
        let sidebar = sidebar_list.clone();
        let meter = context_meter.clone();
        let pending = pending.clone();
        let tray = attachment_tray.clone();
        let scroller = attachment_scroller.clone();
        let details = chat_details.clone();
        let model = model_dropdown.clone();
        let window = window.clone();
        let indexer = indexer.clone();
        let edit_ui_delete = edit_ui.clone();
        sidebar_delete_action.connect_activate(move |_, parameter| {
            let Some(id) = parameter.and_then(|parameter| parameter.str()) else {
                return;
            };
            cancel_edit_for(&edit_ui_delete, id);
            delete_conversation_ui(
                &window,
                &state,
                &conversations,
                &current_id,
                &sidebar,
                &chat,
                &meter,
                &pending,
                &tray,
                &scroller,
                &details,
                &model,
                &indexer,
                id.to_string(),
            );
        });
    }
    window.add_action(&sidebar_delete_action);

    content_box.append(&input_clamp);
    content_box.set_hexpand(true);

    // The conversation stays in the centre; the details panel slides in from
    // the trailing edge without squeezing the message column too far.
    let main_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
    main_row.append(&content_box);
    main_row.append(&chat_details.revealer);
    split.set_content(Some(&main_row));
    toolbar_view.set_content(Some(&split));
    window.set_content(Some(&toolbar_view));

    // Edge reveal: bringing the pointer to the left window edge peeks the
    // conversation list, which collapses again once the pointer moves away.
    // The details panel is only opened and closed from its header toggle.
    {
        const EDGE: f64 = 4.0;
        const HIDE_AFTER_MS: u64 = 480;

        let left_auto = Rc::new(Cell::new(false));
        let left_timer: Rc<RefCell<Option<gtk4::glib::SourceId>>> = Rc::new(RefCell::new(None));
        let last_x = Rc::new(Cell::new(-1.0));

        let motion = gtk4::EventControllerMotion::new();
        // Watch the pointer before the WebView consumes motion events.
        motion.set_propagation_phase(gtk4::PropagationPhase::Capture);
        {
            let window = window.clone();
            let sidebar_box = sidebar_box.clone();
            let sidebar_toggle = sidebar_toggle.clone();
            let left_auto = left_auto.clone();
            let left_timer = left_timer.clone();
            let last_x = last_x.clone();
            motion.connect_motion(move |_, x, _y| {
                last_x.set(x);

                // Left edge -> conversation list.
                if x <= EDGE {
                    if let Some(id) = left_timer.borrow_mut().take() {
                        id.remove();
                    }
                    if !sidebar_toggle.is_active() {
                        sidebar_toggle.set_active(true);
                        left_auto.set(true);
                    }
                } else if left_auto.get() {
                    let shown_width = if sidebar_toggle.is_active() {
                        f64::from(sidebar_box.width())
                    } else {
                        0.0
                    };
                    if x > shown_width + 12.0 {
                        if left_timer.borrow().is_none() {
                            let window_timer = window.clone();
                            let sidebar_box_timer = sidebar_box.clone();
                            let sidebar_toggle_timer = sidebar_toggle.clone();
                            let left_auto_timer = left_auto.clone();
                            let timer_slot = left_timer.clone();
                            let last_x_timer = last_x.clone();
                            let id = gtk4::glib::timeout_add_local_once(
                                std::time::Duration::from_millis(HIDE_AFTER_MS),
                                move || {
                                    *timer_slot.borrow_mut() = None;
                                    if !left_auto_timer.get() {
                                        return;
                                    }
                                    // The panel may have finished its slide
                                    // since the timer was scheduled, so check
                                    // the live geometry before hiding.
                                    let x = last_x_timer.get();
                                    let shown = sidebar_toggle_timer.is_active();
                                    let panel = if shown {
                                        f64::from(sidebar_box_timer.width())
                                    } else {
                                        0.0
                                    };
                                    let hot = x <= EDGE || (shown && x <= panel + 12.0);
                                    if !hot && window_timer.width() > 0 {
                                        sidebar_toggle_timer.set_active(false);
                                        left_auto_timer.set(false);
                                    }
                                },
                            );
                            *left_timer.borrow_mut() = Some(id);
                        }
                    } else if let Some(id) = left_timer.borrow_mut().take() {
                        id.remove();
                    }
                }
            });
        }
        {
            let sidebar_box = sidebar_box.clone();
            let sidebar_toggle = sidebar_toggle.clone();
            let left_auto = left_auto.clone();
            let last_x = last_x.clone();
            motion.connect_leave(move |_| {
                let x = last_x.get();
                // Moving into a popover also counts as leaving the window, so
                // ignore a leave that happens over the open panel itself.
                if left_auto.get() && (x <= EDGE || x > f64::from(sidebar_box.width()) + 12.0) {
                    sidebar_toggle.set_active(false);
                    left_auto.set(false);
                }
            });
        }
        window.add_controller(motion);
    }

    // Initial model fetch
    request_models(tx.clone(), state.lock().unwrap().ollama_url.clone());

    // Bring the search index up to date with whatever changed while the app
    // was closed. Only messages that differ are re-embedded.
    indexer.reconcile(conversation_ids(&conversations));

    // Event handling
    let state_rx = state.clone();
    let model_dropdown_rx = model_dropdown.clone();
    let context_meter_rx = context_meter.clone();
    let chat_rx = chat.clone();
    let action_btn_rx = action_btn.clone();
    let think_action_rx = think_action.clone();
    let think_chip_rx = think_chip.clone();
    let config_rx = config.clone();
    let conversations_rx = conversations.clone();
    let current_id_rx = current_id.clone();
    let sidebar_rx = sidebar_list.clone();
    let tx_rx = tx.clone();
    let chat_details_rx = chat_details.clone();
    let window_rx = window.clone();
    let indexer_rx = indexer.clone();
    let edit_ui_rx = edit_ui.clone();
    let clipboard_rx = gtk4::gdk::Display::default().map(|display| display.clipboard());
    gtk4::glib::spawn_future_local(async move {
        while let Ok(ev) = rx.recv().await {
            match ev {
                UiEvent::ModelsLoaded(models) => {
                    if models.is_empty() {
                        model_dropdown_rx
                            .set_model(Some(&gtk4::StringList::new(&["No models found"])));
                        model_dropdown_rx.set_sensitive(false);
                    } else {
                        let refs: Vec<&str> = models.iter().map(|s| s.as_str()).collect();
                        model_dropdown_rx.set_model(Some(&gtk4::StringList::new(&refs)));
                        let default_model = config_rx
                            .lock()
                            .ok()
                            .and_then(|settings| settings.default_model.clone());
                        let selected = default_model
                            .and_then(|name| models.iter().position(|model| model == &name))
                            .unwrap_or(0);
                        model_dropdown_rx.set_selected(selected as u32);
                        model_dropdown_rx.set_sensitive(true);
                        // The selection may not change when the list reloads,
                        // so ask for capabilities explicitly as well.
                        if let Some(name) = models.get(selected) {
                            let url = state_rx
                                .lock()
                                .map(|state| state.ollama_url.clone())
                                .unwrap_or_default();
                            request_capabilities(tx_rx.clone(), url, name.clone());
                        }
                    }
                }
                UiEvent::ModelsError(err) => {
                    model_dropdown_rx
                        .set_model(Some(&gtk4::StringList::new(&[&format!("Error: {}", err)])));
                    model_dropdown_rx.set_sensitive(false);
                    chat_rx.add_error(&format!("Could not load models: {}", err));
                }
                UiEvent::CapabilitiesLoaded {
                    model,
                    supports_thinking,
                    supports_vision,
                } => {
                    if selected_model(&model_dropdown_rx).as_deref() != Some(model.as_str()) {
                        continue;
                    }
                    let think = {
                        let mut s = state_rx.lock().unwrap();
                        s.supports_thinking = supports_thinking;
                        s.supports_vision = supports_vision;
                        if !supports_thinking {
                            s.think = false;
                        }
                        s.think
                    };
                    if supports_thinking {
                        think_action_rx.set_enabled(true);
                        think_action_rx.set_state(&gtk4::glib::Variant::from(think));
                        set_think_chip(&think_chip_rx, think);
                    } else {
                        think_action_rx.set_enabled(false);
                        think_action_rx.set_state(&gtk4::glib::Variant::from(false));
                        set_think_chip(&think_chip_rx, false);
                    }
                }
                UiEvent::ChatToken { request_id, token } => {
                    // Accumulate for history, ignoring late tokens from a
                    // request that was stopped or superseded by an edit.
                    let mut s = match state_rx.lock() {
                        Ok(state) => state,
                        Err(_) => continue,
                    };
                    if s.active_request != request_id {
                        continue;
                    }
                    s.current_assistant.push_str(&token);
                    drop(s);
                    chat_rx.append_delta(&token);
                }
                UiEvent::ThinkingToken { request_id, token } => {
                    let active = state_rx
                        .lock()
                        .map(|s| s.active_request == request_id)
                        .unwrap_or(false);
                    if !active {
                        continue;
                    }
                    chat_rx.append_thinking(&token);
                }
                UiEvent::ChatDone {
                    request_id,
                    metrics,
                } => {
                    let mut s = state_rx.lock().unwrap();
                    if s.active_request != request_id {
                        continue;
                    }
                    // finalize assistant message into history
                    let assistant_text = s.current_assistant.clone();
                    let changed = !assistant_text.is_empty();
                    let stored_metrics = store::StoredMetrics::from(&metrics);
                    if changed {
                        s.messages.push(
                            store::StoredMessage::new(
                                "assistant",
                                assistant_text.clone(),
                                Vec::new(),
                            )
                            .with_metrics(stored_metrics.clone()),
                        );
                        let mut items = conversations_rx.lock().unwrap();
                        let id = current_id_rx.lock().unwrap().clone();
                        if let Some(id) = id {
                            if let Some(conversation) =
                                items.iter_mut().find(|conversation| conversation.id == id)
                            {
                                conversation.push_message(
                                    store::StoredMessage::new(
                                        "assistant",
                                        assistant_text,
                                        Vec::new(),
                                    )
                                    .with_metrics(stored_metrics),
                                );
                                let _ = store::save(conversation);
                                indexer_rx.index(conversation.clone());
                            }
                        }
                    }
                    let assistant_index = changed.then(|| s.messages.len().saturating_sub(1));
                    s.current_assistant.clear();
                    s.is_generating = false;
                    let prompt_eval_count = metrics.prompt_eval_count;
                    let eval_count = metrics.eval_count;
                    let footer_metrics = metrics.clone();
                    let limit = s.num_ctx;
                    drop(s);
                    action_btn_rx.set_icon_name("mail-send-symbolic");
                    action_btn_rx.set_tooltip_text(Some("Send message"));
                    context_meter_rx.update(limit, prompt_eval_count, eval_count);
                    if changed {
                        refresh_sidebar(&sidebar_rx, &conversations_rx, &current_id_rx);
                    }
                    chat_rx.finish_assistant();
                    if let Some(index) = assistant_index {
                        chat_rx.set_response_metrics(
                            index,
                            &renderer::ResponseFooterMetrics {
                                input: footer_metrics.input_tokens(),
                                output: footer_metrics.output_tokens(),
                                total: footer_metrics.total_tokens(),
                                generation: metrics_generation_seconds(&footer_metrics),
                                first_token: metrics_first_token_seconds(&footer_metrics),
                                speed: metrics_speed(&footer_metrics),
                                prompt_speed: metrics_prompt_speed(&footer_metrics),
                                load: footer_metrics.load_duration.map(nanos_to_secs),
                            },
                        );
                    }
                    refresh_chat_details(
                        &chat_details_rx,
                        &state_rx,
                        &conversations_rx,
                        &current_id_rx,
                        &model_dropdown_rx,
                        &chat_rx,
                    );
                }
                ev @ (UiEvent::ChatError { .. } | UiEvent::ChatStopped { .. }) => {
                    let (request_id, err) = match &ev {
                        UiEvent::ChatError {
                            request_id,
                            message,
                        } => (*request_id, Some(message.clone())),
                        UiEvent::ChatStopped { request_id } => (*request_id, None),
                        _ => unreachable!(),
                    };
                    let mut s = state_rx.lock().unwrap();
                    if s.active_request != request_id {
                        continue;
                    }
                    // Keep the partial answer visible and in history so the next
                    // turn stays consistent with what the user saw. ChatStopped
                    // shares this cleanup but is not shown as an error.
                    let partial = s.current_assistant.clone();
                    let changed = !partial.is_empty();
                    if changed {
                        s.messages.push(store::StoredMessage::new(
                            "assistant",
                            partial.clone(),
                            Vec::new(),
                        ));
                        let mut items = conversations_rx.lock().unwrap();
                        let id = current_id_rx.lock().unwrap().clone();
                        if let Some(id) = id {
                            if let Some(conversation) =
                                items.iter_mut().find(|conversation| conversation.id == id)
                            {
                                conversation.push("assistant", partial);
                                let _ = store::save(conversation);
                                indexer_rx.index(conversation.clone());
                            }
                        }
                    }
                    s.current_assistant.clear();
                    s.is_generating = false;
                    action_btn_rx.set_icon_name("mail-send-symbolic");
                    action_btn_rx.set_tooltip_text(Some("Send message"));
                    drop(s);
                    if changed {
                        refresh_sidebar(&sidebar_rx, &conversations_rx, &current_id_rx);
                    }
                    chat_rx.finish_assistant();
                    if let Some(err) = err {
                        chat_rx.add_error(&err);
                    }
                    refresh_chat_details(
                        &chat_details_rx,
                        &state_rx,
                        &conversations_rx,
                        &current_id_rx,
                        &model_dropdown_rx,
                        &chat_rx,
                    );
                }
                UiEvent::Renderer(event) => match event {
                    renderer::RendererEvent::Copy(text) => {
                        if let Some(clipboard) = &clipboard_rx {
                            clipboard.set_text(&text);
                        }
                    }
                    renderer::RendererEvent::Redo => {
                        regenerate_last(
                            &state_rx,
                            &tx_rx,
                            &chat_rx,
                            &model_dropdown_rx,
                            &action_btn_rx,
                            &conversations_rx,
                            &current_id_rx,
                            &sidebar_rx,
                            &context_meter_rx,
                            &chat_details_rx,
                            &indexer_rx,
                        );
                    }
                    renderer::RendererEvent::PreviewAttachment {
                        index,
                        kind,
                        position,
                    } => {
                        show_attachment_preview(
                            &window_rx,
                            &conversations_rx,
                            &current_id_rx,
                            index,
                            kind,
                            position,
                        );
                    }
                    renderer::RendererEvent::EditPrompt { index, .. } => {
                        begin_edit(&edit_ui_rx, index);
                    }
                },
            }
        }
    });

    // Action button handler (send or stop)
    let state_action = state.clone();
    let tx_action = tx.clone();
    let text_view_action = text_view.clone();
    let chat_action = chat.clone();
    let model_dropdown_action = model_dropdown.clone();
    let action_btn_action = action_btn.clone();
    let cancel_btn_action = cancel_btn.clone();
    let conversations_send = conversations.clone();
    let current_id_send = current_id.clone();
    let sidebar_send = sidebar_list.clone();
    let meter_send = context_meter.clone();
    let pending_send = pending.clone();
    let tray_send = attachment_tray.clone();
    let scroller_send = attachment_scroller.clone();
    let details_send = chat_details.clone();
    let indexer_send = indexer.clone();
    action_btn.connect_clicked(move |_| {
        // If generating, stop
        {
            let s = state_action.lock().unwrap();
            if s.is_generating {
                if let Ok(mut cf) = s.cancel_flag.lock() {
                    *cf = true;
                }
                return;
            }
        }
        // Send
        let buf = text_view_action.buffer();
        let start = buf.start_iter();
        let end = buf.end_iter();
        let text = buf.text(&start, &end, false).to_string();
        let text = text.trim().to_string();
        let pending_items = pending_send.lock().unwrap().clone();
        if text.is_empty() && pending_items.is_empty() {
            return;
        }
        let Some(model_name) = selected_model(&model_dropdown_action) else {
            return;
        };

        let has_images = pending_items
            .iter()
            .any(|attachment| matches!(attachment.kind, PendingKind::Image { .. }));
        let supports_vision = state_action
            .lock()
            .map(|state| state.supports_vision)
            .unwrap_or(false);
        if has_images && !supports_vision {
            chat_action.add_error(
                "This model does not accept images. Choose a vision model or remove the images.",
            );
            return;
        }

        // Text attachments are inlined into the prompt so they replay from the
        // stored message with no extra blob. The log shows only their names.
        let mut content = text.clone();
        let mut text_files = Vec::new();
        for attachment in &pending_items {
            if let PendingKind::Text(file_text) = &attachment.kind {
                text_files.push(attachment.display_name.clone());
                if !content.is_empty() {
                    content.push_str("\n\n");
                }
                content.push_str(&format!("Attached file: {}\n\n", attachment.display_name));
                content.push_str(&fenced_block(file_text));
            }
        }

        // Once the edited prompt is being sent, the held exchange is replaced
        // rather than restored, so drop the stash now.
        let edit_stash = state_action
            .lock()
            .ok()
            .and_then(|mut state| state.edit_stash.take());

        let think = state_action
            .lock()
            .map(|state| state.think)
            .unwrap_or(false);

        // The conversation must exist before images are written to its own
        // attachment directory.
        let (conversation_id, image_names, image_display_names) = {
            let mut items = conversations_send.lock().unwrap();
            let mut id_guard = current_id_send.lock().unwrap();
            let existing = id_guard
                .as_ref()
                .and_then(|id| items.iter().position(|conversation| conversation.id == *id));
            let index = match existing {
                Some(index) => index,
                None => {
                    let mut conversation = store::Conversation::new(Some(model_name.clone()));
                    conversation.think = think;
                    items.push(conversation);
                    let index = items.len() - 1;
                    *id_guard = Some(items[index].id.clone());
                    index
                }
            };
            let id = items[index].id.clone();

            let mut image_names = Vec::new();
            let mut image_display_names = Vec::new();
            for attachment in &pending_items {
                if let PendingKind::Image {
                    bytes, extension, ..
                } = &attachment.kind
                {
                    let name = format!("{}.{}", attachment.id, extension);
                    if store::save_attachment(&id, &name, bytes).is_ok() {
                        image_names.push(name);
                        image_display_names.push(attachment.display_name.clone());
                    }
                }
            }

            let conversation = &mut items[index];
            if let Some(stash) = edit_stash.as_ref() {
                if stash.conversation_id == id {
                    let keep = stash.start_index.min(conversation.messages.len());
                    conversation.messages.truncate(keep);
                }
            }
            if conversation.title.is_empty() {
                let title_source = if text.is_empty() {
                    pending_items
                        .first()
                        .map(|attachment| attachment.display_name.as_str())
                        .unwrap_or("Attachment")
                } else {
                    text.as_str()
                };
                conversation.set_title_from(title_source);
            }
            conversation.model = Some(model_name.clone());
            conversation.think = think;
            conversation.push_message(
                store::StoredMessage::new("user", content.clone(), image_names.clone())
                    .with_image_names(image_display_names.clone())
                    .with_attachments(text.clone(), text_files.clone()),
            );
            let _ = store::save(conversation);
            indexer_send.index(conversation.clone());
            (id, image_names, image_display_names)
        };

        let request_id = {
            let mut s = state_action.lock().unwrap();
            // Each request gets its own cancel flag; retire the previous one
            // and ignore its late events via the request id.
            if let Ok(mut cf) = s.cancel_flag.lock() {
                *cf = true;
            }
            s.cancel_flag = Arc::new(Mutex::new(false));
            s.is_generating = true;
            s.current_assistant.clear();
            s.edit_stash = None;
            s.active_request = s.active_request.wrapping_add(1);
            let request_id = s.active_request;
            s.messages.push(
                store::StoredMessage::new("user", content.clone(), image_names.clone())
                    .with_image_names(image_display_names)
                    .with_attachments(text.clone(), text_files.clone()),
            );
            request_id
        };
        let (user_index, limit) = {
            let s = state_action.lock().unwrap();
            (s.messages.len().saturating_sub(1), s.num_ctx)
        };
        refresh_sidebar(&sidebar_send, &conversations_send, &current_id_send);
        meter_send.reset(limit);
        refresh_chat_details(
            &details_send,
            &state_action,
            &conversations_send,
            &current_id_send,
            &model_dropdown_action,
            &chat_action,
        );

        pending_send.lock().unwrap().clear();
        refresh_attachment_tray(&tray_send, &scroller_send, &pending_send);
        text_view_action.buffer().set_text("");
        let urls: Vec<String> = image_names
            .iter()
            .filter_map(|name| attachment_url(&conversation_id, name))
            .collect();
        cancel_btn_action.set_visible(false);
        chat_action.set_editing(false);
        chat_action.add_user_with_attachments(&text, &urls, &text_files, user_index);
        chat_action.begin_assistant(user_index + 1);
        action_btn_action.set_icon_name("media-playback-stop-symbolic");
        action_btn_action.set_tooltip_text(Some("Stop generating"));

        spawn_chat(
            tx_action.clone(),
            state_action.clone(),
            model_name,
            Some(conversation_id),
            request_id,
        );
    });

    // Preferences: Ollama URL, default model, and num_ctx. Everything else is
    // fixed by design (no system prompt, no keep_alive override).
    let preferences_action = gtk4::gio::SimpleAction::new("preferences", None);
    {
        let state_pref = state.clone();
        let config_pref = config.clone();
        let tx_pref = tx.clone();
        let meter_pref = context_meter.clone();
        let model_pref = model_dropdown.clone();
        let window_pref = window.clone();
        let chat_pref = chat.clone();
        let conversations_pref = conversations.clone();
        let current_id_pref = current_id.clone();
        let details_pref = chat_details.clone();
        let indexer_pref = indexer.clone();
        let index_row_pref = index_prefs_row.clone();
        let index_button_pref = index_prefs_button.clone();
        preferences_action.connect_activate(move |_, _| {
            let (url, num_ctx) = state_pref
                .lock()
                .map(|state| (state.ollama_url.clone(), state.num_ctx))
                .unwrap_or_else(|_| {
                    (
                        settings::DEFAULT_OLLAMA_URL.to_string(),
                        settings::DEFAULT_NUM_CTX,
                    )
                });
            let (default_model, show_generation, show_first_token, show_speed) = config_pref
                .lock()
                .map(|config| {
                    (
                        config.default_model.clone(),
                        config.show_generation_time,
                        config.show_first_token_time,
                        config.show_generation_speed,
                    )
                })
                .unwrap_or((None, true, true, true));
            let models = model_names(&model_pref);

            let url_row = adw::EntryRow::new();
            url_row.set_title("Ollama URL");
            url_row.set_text(&url);

            let adjustment = gtk4::Adjustment::new(
                num_ctx as f64,
                settings::MIN_NUM_CTX as f64,
                settings::MAX_NUM_CTX as f64,
                512.0,
                4096.0,
                0.0,
            );
            let ctx_row = adw::SpinRow::new(Some(&adjustment), 1.0, 0);
            ctx_row.set_title("Context size (num_ctx)");
            ctx_row.set_tooltip_text(Some("Sent with every request as options.num_ctx."));

            let model_row = adw::ComboRow::new();
            model_row.set_title("Default model");
            let mut names = vec!["No default".to_string()];
            names.extend(models.iter().cloned());
            let name_refs: Vec<&str> = names.iter().map(String::as_str).collect();
            model_row.set_model(Some(&gtk4::StringList::new(&name_refs)));
            let selected = default_model
                .and_then(|name| models.iter().position(|model| model == &name))
                .map(|index| index as u32 + 1)
                .unwrap_or(0);
            model_row.set_selected(selected);

            let generation_time_row = adw::SwitchRow::new();
            generation_time_row.set_title("Generation time");
            generation_time_row.set_subtitle("Shown as “12.34 s”");
            generation_time_row.set_active(show_generation);
            let first_token_row = adw::SwitchRow::new();
            first_token_row.set_title("Time to first token");
            first_token_row.set_subtitle("Shown as “0.42 s”");
            first_token_row.set_active(show_first_token);
            let speed_row = adw::SwitchRow::new();
            speed_row.set_title("Generation speed");
            speed_row.set_subtitle("Shown as “42 tokens/s”");
            speed_row.set_active(show_speed);

            let connection_group = adw::PreferencesGroup::new();
            connection_group.set_title("Connection");
            connection_group.add(&url_row);
            let generation_group = adw::PreferencesGroup::new();
            generation_group.set_title("Generation");
            generation_group.add(&ctx_row);
            generation_group.add(&model_row);
            let appearance_group = adw::PreferencesGroup::new();
            appearance_group.set_title("Appearance");
            appearance_group.set_description(Some("Details shown on the bottom of each response."));
            appearance_group.add(&generation_time_row);
            appearance_group.add(&first_token_row);
            appearance_group.add(&speed_row);

            // Semantic search index. Embedding happens in the background as
            // conversations change; Rebuild re-embeds everything.
            let embedding_row = adw::ActionRow::new();
            embedding_row.set_title("Embedding model");
            embedding_row.set_subtitle(search::EMBED_MODEL);
            embedding_row.set_tooltip_text(Some(
                "Used to index conversations. Install it with: ollama pull nomic-embed-text",
            ));

            let rebuild_row = adw::ActionRow::new();
            rebuild_row.set_title("Search index");
            rebuild_row.set_subtitle("Rebuilds every conversation from scratch");
            let rebuild_btn = gtk4::Button::with_label("Rebuild");
            rebuild_btn.set_valign(gtk4::Align::Center);
            rebuild_btn.add_css_class("flat");
            rebuild_row.add_suffix(&rebuild_btn);
            rebuild_row.set_activatable_widget(Some(&rebuild_btn));

            let search_group = adw::PreferencesGroup::new();
            search_group.set_title("Search");
            search_group.set_description(Some(
                "Conversations are indexed in the background so they can be searched by meaning.",
            ));
            search_group.add(&embedding_row);
            search_group.add(&rebuild_row);

            let page = adw::PreferencesPage::new();
            page.add(&connection_group);
            page.add(&generation_group);
            page.add(&appearance_group);
            page.add(&search_group);

            let toolbar = adw::ToolbarView::new();
            let header = adw::HeaderBar::new();
            let cancel_btn = gtk4::Button::with_label("Cancel");
            let save_btn = gtk4::Button::with_label("Save");
            save_btn.add_css_class("suggested-action");
            header.pack_start(&cancel_btn);
            header.pack_end(&save_btn);
            toolbar.add_top_bar(&header);
            toolbar.set_content(Some(&page));

            let dialog = adw::Dialog::builder()
                .title("Preferences")
                .content_width(460)
                .content_height(560)
                .child(&toolbar)
                .build();

            {
                let dialog_close = dialog.clone();
                cancel_btn.connect_clicked(move |_| {
                    dialog_close.close();
                });
            }
            {
                let dialog_close = dialog.clone();
                let state = state_pref.clone();
                let config = config_pref.clone();
                let tx = tx_pref.clone();
                let meter = meter_pref.clone();
                let model_dropdown = model_pref.clone();
                let chat = chat_pref.clone();
                let conversations = conversations_pref.clone();
                let current_id = current_id_pref.clone();
                let details = details_pref.clone();
                let indexer = indexer_pref.clone();
                save_btn.connect_clicked(move |_| {
                    let Some(url) = settings::Settings::clean_url(url_row.text().as_str()) else {
                        let alert = adw::AlertDialog::new(
                            Some("Invalid URL"),
                            Some("Use an http:// or https:// address."),
                        );
                        alert.add_response("ok", "OK");
                        alert.set_close_response("ok");
                        alert.present(Some(&dialog_close));
                        return;
                    };
                    let num_ctx = (ctx_row.value() as u32)
                        .clamp(settings::MIN_NUM_CTX, settings::MAX_NUM_CTX);
                    let default_model = if model_row.selected() == 0 {
                        None
                    } else {
                        model_row.selected_item().and_then(|item| {
                            item.downcast::<gtk4::StringObject>()
                                .ok()
                                .map(|text| text.string().to_string())
                        })
                    };
                    let show_generation = generation_time_row.is_active();
                    let show_first_token = first_token_row.is_active();
                    let show_speed = speed_row.is_active();
                    {
                        let mut config = config.lock().unwrap();
                        config.ollama_url = url.clone();
                        config.num_ctx = num_ctx;
                        config.default_model = default_model.clone();
                        config.show_generation_time = show_generation;
                        config.show_first_token_time = show_first_token;
                        config.show_generation_speed = show_speed;
                        if let Err(error) = settings::save(&config) {
                            eprintln!("settings: could not save: {error}");
                        }
                    }
                    chat.set_response_display(show_generation, show_first_token, show_speed);
                    let url_changed = {
                        let mut state = state.lock().unwrap();
                        let changed = state.ollama_url != url;
                        state.ollama_url = url.clone();
                        state.num_ctx = num_ctx;
                        changed
                    };
                    indexer.set_url(url.clone());
                    meter.reset(num_ctx);
                    refresh_chat_details(
                        &details,
                        &state,
                        &conversations,
                        &current_id,
                        &model_dropdown,
                        &chat,
                    );
                    if url_changed {
                        model_dropdown
                            .set_model(Some(&gtk4::StringList::new(&["Loading models..."])));
                        model_dropdown.set_sensitive(false);
                        request_models(tx.clone(), url);
                    } else if let Some(name) = default_model {
                        select_model(&model_dropdown, &name);
                    }
                    dialog_close.close();
                });
            }
            {
                let indexer = indexer_pref.clone();
                let conversations = conversations_pref.clone();
                rebuild_btn.connect_clicked(move |_| {
                    let snapshot = conversation_ids(&conversations);
                    indexer.rebuild(snapshot);
                });
            }
            // The index event loop updates these while the dialog is open.
            *index_row_pref.borrow_mut() = Some(rebuild_row.clone());
            *index_button_pref.borrow_mut() = Some(rebuild_btn.clone());
            {
                let row = index_row_pref.clone();
                let button = index_button_pref.clone();
                dialog.connect_closed(move |_| {
                    *row.borrow_mut() = None;
                    *button.borrow_mut() = None;
                });
            }
            // Show how much is indexed right now, without waiting for a change.
            {
                let receiver = indexer_pref.count();
                let row = index_row_pref.clone();
                gtk4::glib::spawn_future_local(async move {
                    if let Ok(count) = receiver.recv().await
                        && let Some(row) = row.borrow().as_ref()
                    {
                        row.set_subtitle(&format!(
                            "{count} chunk(s) indexed. Rebuild to re-embed everything."
                        ));
                    }
                });
            }
            dialog.present(Some(&window_pref));
        });
    }
    window.add_action(&preferences_action);

    // Semantic search over every conversation. The dialog is opened from the
    // header button, the hamburger menu and Ctrl+Shift+F.
    let search_action = gtk4::gio::SimpleAction::new("search", None);
    {
        let window = window.clone();
        let view = view.clone();
        let indexer = indexer.clone();
        search_action.connect_activate(move |_, _| {
            show_search_dialog(&window, &view, &indexer);
        });
    }
    window.add_action(&search_action);
    {
        let action = search_action.clone();
        search_btn.connect_clicked(move |_| action.activate(None));
    }

    app.set_accels_for_action("win.new-chat", &["<Control>n"]);
    app.set_accels_for_action("win.search", &["<Control><Shift>f"]);
    app.set_accels_for_action("win.preferences", &["<Control>comma"]);

    if std::env::var_os("MAIMAKTERION_TEST").is_some() {
        let mode = std::env::var("MAIMAKTERION_TEST").unwrap_or_default();
        let window_t = window.clone();
        let action = action_btn.clone();
        let text = text_view.clone();
        let state_t = state.clone();
        let conversations_t = conversations.clone();
        let current_t = current_id.clone();
        let sidebar_t = sidebar_list.clone();
        let chat_t = chat.clone();
        eprintln!("TEST: mode {mode}");
        gtk4::glib::timeout_add_seconds_local(2, move || {
            match mode.as_str() {
                "seed" => {
                    eprintln!("TEST: seeding conversation");
                    let mut conversation = store::Conversation::new(Some("qwen4:latest".into()));
                    conversation.set_title_from("hi");
                    conversation.push("user", "hi".to_string());
                    conversation.push("assistant", "good noon !".to_string());
                    let _ = store::save(&conversation);
                    eprintln!("TEST: saved");
                    let id = conversation.id.clone();
                    let history = conversation.messages.clone();
                    conversations_t.lock().unwrap().push(conversation);
                    eprintln!("TEST: pushed");
                    state_t.lock().unwrap().messages = history.clone();
                    eprintln!("TEST: state messages");
                    *current_t.lock().unwrap() = Some(id.clone());
                    eprintln!("TEST: current id");
                    refresh_sidebar(&sidebar_t, &conversations_t, &current_t);
                    eprintln!("TEST: sidebar refreshed");
                    replay_history(&chat_t, &id, &history);
                    eprintln!("TEST: history replayed");
                    let window2 = window_t.clone();
                    gtk4::glib::timeout_add_seconds_local(1, move || {
                        eprintln!("TEST: seeded, emitting attach");
                        let _ =
                            gtk4::prelude::WidgetExt::activate_action(&window2, "add-file", None);
                        gtk4::glib::ControlFlow::Break
                    });
                }
                "attach" => {
                    eprintln!("TEST: emitting attach");
                    let _ = gtk4::prelude::WidgetExt::activate_action(&window_t, "add-file", None);
                }
                "send-then-attach" => {
                    eprintln!("TEST: sending message");
                    text.buffer().set_text("Say hi in one word.");
                    action.emit_clicked();
                    let window2 = window_t.clone();
                    let state2 = state_t.clone();
                    gtk4::glib::timeout_add_local(
                        std::time::Duration::from_millis(500),
                        move || {
                            let generating = state2
                                .lock()
                                .map(|state| state.is_generating)
                                .unwrap_or(false);
                            if generating {
                                return gtk4::glib::ControlFlow::Continue;
                            }
                            eprintln!("TEST: generating done, emitting attach");
                            let _ = gtk4::prelude::WidgetExt::activate_action(
                                &window2, "add-file", None,
                            );
                            gtk4::glib::ControlFlow::Break
                        },
                    );
                }
                _ => {}
            }
            gtk4::glib::ControlFlow::Break
        });
    }

    window.present();
}

/// Mirror the GTK interface font into the WebView so the log matches the rest
/// of the window. GTK font names look like "Cantarell 11".
fn push_font(chat: &renderer::ChatRenderer, settings: &gtk4::Settings) {
    let Some(name) = settings.gtk_font_name() else {
        return;
    };
    let (family, size) = match name.rsplit_once(' ') {
        Some((family, size)) => match size.parse::<f64>() {
            Ok(points) if points > 0.0 => (family.to_string(), points * 96.0 / 72.0),
            _ => (name.to_string(), 15.0),
        },
        None => (name.to_string(), 15.0),
    };
    chat.set_font(&family, size);
}

/// Open the semantic search dialog. Typing runs a debounced hybrid search and
/// each result opens its conversation at the matching message.
fn show_search_dialog(window: &adw::ApplicationWindow, view: &ChatView, indexer: &search::Indexer) {
    let entry = gtk4::SearchEntry::new();
    entry.set_placeholder_text(Some("Search all conversations"));
    entry.set_margin_top(8);
    entry.set_margin_bottom(8);
    entry.set_margin_start(12);
    entry.set_margin_end(12);

    let status = gtk4::Label::new(None);
    status.add_css_class("dim-label");
    status.add_css_class("caption");
    status.set_xalign(0.0);
    status.set_margin_start(14);
    status.set_margin_end(14);
    status.set_margin_bottom(6);

    let spinner = gtk4::Spinner::new();
    spinner.set_visible(false);
    spinner.set_tooltip_text(Some("Searching"));

    let results = gtk4::ListBox::new();
    results.add_css_class("navigation-sidebar");
    results.set_selection_mode(gtk4::SelectionMode::Single);
    let scroller = gtk4::ScrolledWindow::new();
    scroller.set_child(Some(&results));
    scroller.set_vexpand(true);

    let content = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    content.append(&entry);
    content.append(&status);
    content.append(&scroller);

    let header = adw::HeaderBar::new();
    header.set_title_widget(Some(&gtk4::Label::new(Some("Search"))));
    header.pack_end(&spinner);
    let toolbar = adw::ToolbarView::new();
    toolbar.add_top_bar(&header);
    toolbar.set_content(Some(&content));

    let dialog = adw::Dialog::builder()
        .title("Search")
        .content_width(560)
        .content_height(560)
        .child(&toolbar)
        .build();

    // The hits of the latest search, looked up by row index on activation.
    let hits: Rc<RefCell<Vec<search::Hit>>> = Rc::new(RefCell::new(Vec::new()));
    {
        let view = view.clone();
        let dialog = dialog.clone();
        let hits = hits.clone();
        results.connect_row_activated(move |_, row| {
            let hit = hits.borrow().get(row.index().max(0) as usize).cloned();
            if let Some(hit) = hit {
                view.open(&hit.conversation_id, Some(hit.message_index));
                dialog.close();
            }
        });
    }

    // Debounce typing so a search runs only after the user pauses. Stale
    // timers are not removed (a fired source cannot be removed safely); they
    // just see a newer generation and do nothing.
    let generation = Rc::new(Cell::new(0u64));
    {
        let view = view.clone();
        let indexer = indexer.clone();
        let results = results.clone();
        let status = status.clone();
        let spinner = spinner.clone();
        let generation = generation.clone();
        entry.connect_search_changed(move |entry| {
            clear_results(&results);
            hits.borrow_mut().clear();
            generation.set(generation.get().wrapping_add(1));
            let current = generation.get();
            let query = entry.text().trim().to_string();
            if query.is_empty() {
                status.set_text("");
                spinner.set_visible(false);
                spinner.stop();
                return;
            }
            let view = view.clone();
            let indexer = indexer.clone();
            let results = results.clone();
            let status = status.clone();
            let spinner = spinner.clone();
            let hits = hits.clone();
            let generation = generation.clone();
            gtk4::glib::timeout_add_local_once(std::time::Duration::from_millis(250), move || {
                // A newer keystroke superseded this timer.
                if generation.get() != current {
                    return;
                }
                spinner.set_visible(true);
                spinner.start();
                status.set_text("Searching…");
                let receiver = indexer.search(query, 30);
                let view = view.clone();
                let results = results.clone();
                let status = status.clone();
                let spinner = spinner.clone();
                let hits = hits.clone();
                gtk4::glib::spawn_future_local(async move {
                    let reply = receiver.recv().await;
                    // A newer query has been typed; drop this stale reply.
                    if generation.get() != current {
                        return;
                    }
                    spinner.stop();
                    spinner.set_visible(false);
                    match reply {
                        Ok(search::SearchReply::Hits(found)) => {
                            let count = found.len();
                            *hits.borrow_mut() = found;
                            if count == 0 {
                                status.set_text("No matches");
                                return;
                            }
                            status.set_text(&format!(
                                "{count} result{}",
                                if count == 1 { "" } else { "s" }
                            ));
                            for (index, hit) in hits.borrow().iter().enumerate() {
                                let title = conversation_title(&view, &hit.conversation_id);
                                results.append(&build_result_row(&title, hit));
                                if index == 0
                                    && let Some(row) = results.row_at_index(0)
                                {
                                    results.select_row(Some(&row));
                                }
                            }
                        }
                        Ok(search::SearchReply::Error(error)) => {
                            status.set_text(&error);
                        }
                        Err(_) => status.set_text("Search failed"),
                    }
                });
            });
        });
    }

    dialog.present(Some(window));
    entry.grab_focus();
}

/// The sidebar title of a conversation, for a search result.
fn conversation_title(view: &ChatView, id: &str) -> String {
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

fn build_result_row(title: &str, hit: &search::Hit) -> gtk4::ListBoxRow {
    let body = gtk4::Box::new(gtk4::Orientation::Vertical, 3);
    body.set_margin_top(8);
    body.set_margin_bottom(8);
    body.set_margin_start(12);
    body.set_margin_end(12);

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

    let score = gtk4::Label::new(Some(&format!("{:.0}%", hit.score)));
    score.add_css_class("caption");
    score.add_css_class("search-score");
    // `nomic-embed-text` sits near 0.5 for unrelated text, so a high score
    // stands out only above roughly 75.
    if hit.score >= 75.0 {
        score.add_css_class("high");
    }
    score.set_valign(gtk4::Align::Center);
    score.set_tooltip_text(Some(
        "How close this result is to your query (embedding similarity).",
    ));

    head.append(&role);
    head.append(&conversation);
    head.append(&score);

    let snippet = gtk4::Label::new(Some(&hit.snippet));
    snippet.set_wrap(true);
    snippet.set_xalign(0.0);
    snippet.set_lines(3);
    snippet.set_ellipsize(gtk4::pango::EllipsizeMode::End);

    body.append(&head);
    body.append(&snippet);

    let row = gtk4::ListBoxRow::new();
    row.set_activatable(true);
    row.set_child(Some(&body));
    row
}

fn clear_results(results: &gtk4::ListBox) {
    while let Some(child) = results.first_child() {
        results.remove(&child);
    }
}

/// Regenerate the last answer: drop it, replay the remaining history, and ask
/// the model again. Used by the per-message Redo action.
#[allow(clippy::too_many_arguments)]
fn regenerate_last(
    state: &Arc<Mutex<AppState>>,
    tx: &async_channel::Sender<UiEvent>,
    chat: &renderer::ChatRenderer,
    model_dropdown: &gtk4::DropDown,
    action_btn: &gtk4::Button,
    conversations: &Arc<Mutex<Vec<store::Conversation>>>,
    current_id: &Arc<Mutex<Option<String>>>,
    sidebar: &gtk4::ListBox,
    meter: &ContextMeter,
    details: &ChatDetails,
    indexer: &search::Indexer,
) {
    let Some(model_name) = selected_model(model_dropdown) else {
        return;
    };
    let Some(conversation_id) = current_id.lock().unwrap().clone() else {
        return;
    };
    let (history, request_id) = {
        let mut s = match state.lock() {
            Ok(state) => state,
            Err(_) => return,
        };
        if s.is_generating || s.edit_stash.is_some() {
            return;
        }
        if s.messages
            .last()
            .map(|message| message.role == "assistant")
            .unwrap_or(false)
        {
            s.messages.pop();
        }
        if s.messages.is_empty() {
            return;
        }
        s.is_generating = true;
        if let Ok(mut cf) = s.cancel_flag.lock() {
            *cf = true;
        }
        s.cancel_flag = Arc::new(Mutex::new(false));
        s.active_request = s.active_request.wrapping_add(1);
        let request_id = s.active_request;
        s.current_assistant.clear();
        (s.messages.clone(), request_id)
    };
    {
        let mut items = conversations.lock().unwrap();
        if let Some(conversation) = items
            .iter_mut()
            .find(|conversation| conversation.id == conversation_id)
        {
            if conversation
                .messages
                .last()
                .map(|message| message.role == "assistant")
                .unwrap_or(false)
            {
                conversation.messages.pop();
                conversation.touch();
                let _ = store::save(conversation);
                indexer.index(conversation.clone());
            }
        }
    }
    refresh_sidebar(sidebar, conversations, current_id);
    replay_history(chat, &conversation_id, &history);
    chat.begin_assistant(history.len());
    let limit = state
        .lock()
        .map(|state| state.num_ctx)
        .unwrap_or(settings::DEFAULT_NUM_CTX);
    meter.reset(limit);
    action_btn.set_icon_name("media-playback-stop-symbolic");
    action_btn.set_tooltip_text(Some("Stop generating"));
    refresh_chat_details(
        details,
        state,
        conversations,
        current_id,
        model_dropdown,
        chat,
    );
    spawn_chat(
        tx.clone(),
        state.clone(),
        model_name,
        Some(conversation_id),
        request_id,
    );
}

/// Load the latest user prompt back into the composer and park the held
/// exchange. Images and inlined text files become pending attachments again.
/// The stored conversation is left untouched until the edit is sent or
/// cancelled.
fn begin_edit(ui: &EditUi, index: usize) -> bool {
    let Some(conversation_id) = ui.current_id.lock().unwrap().clone() else {
        return false;
    };
    let (history, latest_user) = {
        let mut s = match ui.state.lock() {
            Ok(state) => state,
            Err(_) => return false,
        };
        if s.edit_stash.is_some() {
            return false;
        }
        // Only the latest user prompt can be edited, even if a stale renderer
        // action arrives after the history moved on.
        let Some(latest_user_index) = s
            .messages
            .iter()
            .rposition(|message| message.role == "user")
        else {
            return false;
        };
        if index != latest_user_index {
            return false;
        }

        let was_generating = s.is_generating;
        let partial = if was_generating {
            if let Ok(mut cf) = s.cancel_flag.lock() {
                *cf = true;
            }
            // Ignore any late tokens or ChatStopped from the cancelled request.
            s.active_request = s.active_request.wrapping_add(1);
            s.is_generating = false;
            std::mem::take(&mut s.current_assistant)
        } else {
            String::new()
        };

        let mut held = s.messages.split_off(index);
        let partial_assistant = was_generating && !partial.is_empty();
        if partial_assistant {
            held.push(store::StoredMessage::new("assistant", partial, Vec::new()));
        }
        let Some(latest_user) = held
            .first()
            .and_then(|message| (message.role == "user").then(|| message.clone()))
        else {
            s.messages.extend(held);
            return false;
        };
        let start_index = s.messages.len();
        s.edit_stash = Some(EditStash {
            conversation_id: conversation_id.clone(),
            start_index,
            messages: held,
            partial_assistant,
        });
        (s.messages.clone(), latest_user)
    };

    // Restore every attachment of the held user prompt to the composer tray.
    let mut restored = Vec::new();
    for (position, name) in latest_user.images.iter().enumerate() {
        if restored.len() >= MAX_ATTACHMENTS {
            break;
        }
        if let Some(path) = store::attachment_path(&conversation_id, name) {
            let file = gtk4::gio::File::for_path(path);
            if let Ok(mut attachment) = pending_from_file(&file) {
                attachment.display_name = latest_user
                    .image_names
                    .get(position)
                    .cloned()
                    .unwrap_or_else(|| "Attached image".to_string());
                restored.push(attachment);
            }
        }
    }
    let text_bodies = attached_file_bodies(&latest_user.content);
    for (position, name) in latest_user.files.iter().enumerate() {
        if restored.len() >= MAX_ATTACHMENTS {
            break;
        }
        if let Some((_, body)) = text_bodies.get(position) {
            restored.push(PendingAttachment::text(name.clone(), body.clone()));
        }
    }
    {
        let mut items = ui.pending.lock().unwrap();
        items.clear();
        items.extend(restored);
    }
    refresh_attachment_tray(&ui.tray, &ui.scroller, &ui.pending);

    ui.text_view.buffer().set_text(latest_user.shown_text());
    let buffer = ui.text_view.buffer();
    buffer.place_cursor(&buffer.end_iter());
    replay_history(&ui.chat, &conversation_id, &history);
    ui.chat.set_editing(true);
    ui.cancel_btn.set_visible(true);
    ui.action_btn.set_icon_name("mail-send-symbolic");
    ui.action_btn.set_tooltip_text(Some("Send message"));
    let limit = ui
        .state
        .lock()
        .map(|state| state.num_ctx)
        .unwrap_or(settings::DEFAULT_NUM_CTX);
    ui.meter.reset(limit);
    refresh_chat_details(
        &ui.details,
        &ui.state,
        &ui.conversations,
        &ui.current_id,
        &ui.model_dropdown,
        &ui.chat,
    );
    ui.text_view.grab_focus();
    true
}

/// Discard the edit draft and restore the held latest user message and answer.
/// Returns true when an edit was in progress.
fn cancel_edit(ui: &EditUi) -> bool {
    let Some(conversation_id) = ui.current_id.lock().unwrap().clone() else {
        return false;
    };
    let (stash, history) = {
        let mut s = match ui.state.lock() {
            Ok(state) => state,
            Err(_) => return false,
        };
        let Some(stash) = s.edit_stash.as_ref() else {
            return false;
        };
        if stash.conversation_id != conversation_id {
            return false;
        }
        let stash = s.edit_stash.take().unwrap();
        s.messages.extend(stash.messages.iter().cloned());
        s.current_assistant.clear();
        s.is_generating = false;
        (stash, s.messages.clone())
    };

    // A partial answer captured mid-stream was never written to the store, so
    // persist it before restoring the conversation view.
    if stash.partial_assistant {
        let mut persisted = None;
        {
            let mut items = ui.conversations.lock().unwrap();
            if let Some(conversation) = items
                .iter_mut()
                .find(|conversation| conversation.id == stash.conversation_id)
            {
                let keep = stash.start_index.min(conversation.messages.len());
                conversation.messages.truncate(keep);
                conversation.messages.extend(stash.messages.iter().cloned());
                let _ = store::save(conversation);
                persisted = Some(conversation.clone());
            }
        }
        if let Some(conversation) = persisted {
            ui.indexer.index(conversation);
            refresh_sidebar(&ui.sidebar, &ui.conversations, &ui.current_id);
        }
    }

    ui.pending.lock().unwrap().clear();
    refresh_attachment_tray(&ui.tray, &ui.scroller, &ui.pending);
    ui.text_view.buffer().set_text("");
    replay_history(&ui.chat, &stash.conversation_id, &history);
    ui.chat.set_editing(false);
    ui.cancel_btn.set_visible(false);
    ui.action_btn.set_icon_name("mail-send-symbolic");
    ui.action_btn.set_tooltip_text(Some("Send message"));
    let limit = ui
        .state
        .lock()
        .map(|state| state.num_ctx)
        .unwrap_or(settings::DEFAULT_NUM_CTX);
    ui.meter.reset(limit);
    refresh_chat_details(
        &ui.details,
        &ui.state,
        &ui.conversations,
        &ui.current_id,
        &ui.model_dropdown,
        &ui.chat,
    );
    true
}

/// Cancel edit mode only when it belongs to `conversation_id`.
fn cancel_edit_for(ui: &EditUi, conversation_id: &str) -> bool {
    let matches = ui
        .state
        .lock()
        .map(|state| {
            state
                .edit_stash
                .as_ref()
                .is_some_and(|stash| stash.conversation_id == conversation_id)
        })
        .unwrap_or(false);
    if matches { cancel_edit(ui) } else { false }
}

fn format_grouped(value: u64) -> String {
    let digits = value.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

fn format_compact(value: u64) -> String {
    if value >= 1_000_000 {
        format!("{:.1}M", value as f64 / 1_000_000.0)
    } else if value >= 1_000 {
        format!("{:.1}k", value as f64 / 1_000.0)
    } else {
        value.to_string()
    }
}

/// Rough local estimate used when the provider did not report usage.
///
/// ASCII text averages about four characters per token. CJK scripts average
/// close to one token per character, while other non-ASCII scripts sit in
/// between. Counting quarter-tokens keeps the result integral and cheap.
fn estimate_tokens(text: &str) -> u64 {
    let mut quarter_tokens: u64 = 0;
    for ch in text.chars() {
        quarter_tokens += if ch.is_ascii() {
            1
        } else if is_dense_script(ch) {
            4
        } else {
            2
        };
    }
    quarter_tokens.div_ceil(4)
}

/// Scripts whose tokenizers usually emit one token per character.
fn is_dense_script(ch: char) -> bool {
    matches!(
        ch as u32,
        0x1100..=0x11FF
            | 0x1F000..=0x1FAFF
            | 0x2E80..=0x2EFF
            | 0x3000..=0x303F
            | 0x3040..=0x30FF
            | 0x3400..=0x4DBF
            | 0x4E00..=0x9FFF
            | 0xA960..=0xA97F
            | 0xAC00..=0xD7AF
            | 0xF900..=0xFAFF
            | 0xFF00..=0xFFEF
            | 0x20000..=0x2FA1F
    )
}

fn format_seconds(seconds: Option<f64>) -> String {
    match seconds {
        Some(value) if value.is_finite() && value >= 0.0 => format!("{value:.2} s"),
        _ => "—".to_string(),
    }
}

fn format_speed(speed: Option<f64>) -> String {
    match speed {
        Some(value) if value.is_finite() && value >= 0.0 => format!("{value:.1} tokens/s"),
        _ => "—".to_string(),
    }
}

fn nanos_to_secs(nanos: u64) -> f64 {
    nanos as f64 / 1_000_000_000.0
}

/// Tokens per second from a count and a duration reported in nanoseconds.
/// Ollama durations are nanoseconds; a missing or zero duration yields `None`
/// instead of an infinite rate.
fn tokens_per_second(count: Option<u64>, duration_ns: Option<u64>) -> Option<f64> {
    match (count, duration_ns) {
        (Some(count), Some(duration)) if duration > 0 => {
            Some(count as f64 * 1_000_000_000.0 / duration as f64)
        }
        _ => None,
    }
}

/// Wall-clock generation time: Ollama's own eval duration when present,
/// otherwise the client-measured span between the first content token and the
/// end of the stream.
fn metrics_generation_seconds(metrics: &ResponseMetrics) -> Option<f64> {
    let measured = match (metrics.total_elapsed_secs, metrics.first_content_token_secs) {
        (Some(total), Some(first)) if total >= first => Some(total - first),
        (Some(total), None) => Some(total),
        _ => None,
    };
    metrics
        .eval_duration
        .map(nanos_to_secs)
        .or(measured)
        .or(metrics.total_duration.map(nanos_to_secs))
}

/// Prompt evaluation plus model load, used as a fallback for the first token
/// when no streaming timing was recorded.
fn metrics_prompt_seconds(metrics: &ResponseMetrics) -> Option<f64> {
    match (metrics.prompt_eval_duration, metrics.load_duration) {
        (Some(prompt), Some(load)) => Some(nanos_to_secs(prompt) + nanos_to_secs(load)),
        (Some(prompt), None) => Some(nanos_to_secs(prompt)),
        _ => None,
    }
}

fn metrics_first_token_seconds(metrics: &ResponseMetrics) -> Option<f64> {
    metrics
        .first_any_token_secs
        .or_else(|| metrics_prompt_seconds(metrics))
}

fn metrics_speed(metrics: &ResponseMetrics) -> Option<f64> {
    metrics.output_tokens_per_second().or_else(|| {
        match (metrics.eval_count, metrics_generation_seconds(metrics)) {
            (Some(count), Some(seconds)) if seconds > 0.0 => Some(count as f64 / seconds),
            _ => None,
        }
    })
}

/// Prompt-evaluation throughput: `prompt_eval_count / prompt_eval_duration`.
fn metrics_prompt_speed(metrics: &ResponseMetrics) -> Option<f64> {
    metrics.prompt_tokens_per_second()
}

/// Load durations at or below this were not a load. When the model is
/// already resident Ollama reports a millisecond-scale `load_duration`
/// (measured ~1 ms), while a real (re)load takes seconds (measured ~38 s
/// for the 37 GB local model); 0.1 s sits orders of magnitude from both.
const MODEL_LOAD_MIN_SECS: f64 = 0.1;

/// The load time of one answer, but only when that turn actually loaded
/// the model. Answers served by the already-loaded model are excluded so
/// they do not drag the model-load average far below the real reload cost.
fn metrics_model_load_seconds(metrics: &ResponseMetrics) -> Option<f64> {
    metrics
        .load_duration
        .map(nanos_to_secs)
        .filter(|secs| *secs > MODEL_LOAD_MIN_SECS)
}

/// Mean of the present values, or `None` when there are none. Negative or
/// non-finite samples are dropped rather than poisoning the average.
fn average_value(values: impl Iterator<Item = Option<f64>>) -> Option<f64> {
    let (sum, count) = values
        .filter_map(|value| value.filter(|value| value.is_finite() && *value >= 0.0))
        .fold((0.0, 0usize), |(sum, count), value| {
            (sum + value, count + 1)
        });
    if count == 0 {
        None
    } else {
        Some(sum / count as f64)
    }
}

/// Per-answer performance values averaged over a whole conversation, for
/// the details panel. Each field is the mean of the answers that reported
/// that measurement (speeds included: the mean of the per-answer rates).
/// Model load is stricter — only answers that actually (re)loaded the
/// model count, per `metrics_model_load_seconds`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct PerformanceAverages {
    generation_secs: Option<f64>,
    first_token_secs: Option<f64>,
    generation_speed: Option<f64>,
    prompt_speed: Option<f64>,
    model_load_secs: Option<f64>,
    total_secs: Option<f64>,
    /// Answers that carried any metrics at all.
    measured_answers: usize,
    /// Answers included in the model-load average.
    model_load_count: usize,
}

impl PerformanceAverages {
    fn has_any(&self) -> bool {
        [
            self.generation_secs,
            self.first_token_secs,
            self.generation_speed,
            self.prompt_speed,
            self.model_load_secs,
            self.total_secs,
        ]
        .iter()
        .any(|value| value.is_some())
    }
}

fn performance_averages(metrics: &[ResponseMetrics]) -> PerformanceAverages {
    PerformanceAverages {
        generation_secs: average_value(metrics.iter().map(metrics_generation_seconds)),
        first_token_secs: average_value(metrics.iter().map(metrics_first_token_seconds)),
        generation_speed: average_value(metrics.iter().map(metrics_speed)),
        prompt_speed: average_value(metrics.iter().map(metrics_prompt_speed)),
        model_load_secs: average_value(metrics.iter().map(metrics_model_load_seconds)),
        total_secs: average_value(metrics.iter().map(|m| m.total_duration.map(nanos_to_secs))),
        measured_answers: metrics.len(),
        model_load_count: metrics
            .iter()
            .filter(|metrics| metrics_model_load_seconds(metrics).is_some())
            .count(),
    }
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

/// Rename dialog shared by the header menu and the sidebar row menu.
fn rename_conversation_ui(
    window: &adw::ApplicationWindow,
    conversations: &Arc<Mutex<Vec<store::Conversation>>>,
    current_id: &Arc<Mutex<Option<String>>>,
    sidebar: &gtk4::ListBox,
    id: String,
) {
    let title = {
        let items = conversations.lock().unwrap();
        match items.iter().find(|conversation| conversation.id == id) {
            Some(conversation) => conversation.title.clone(),
            None => return,
        }
    };

    let entry = gtk4::Entry::new();
    entry.set_text(&title);
    entry.set_activates_default(true);
    entry.set_margin_top(8);
    entry.set_margin_bottom(8);

    let dialog = adw::AlertDialog::new(Some("Rename Conversation"), None);
    dialog.add_response("cancel", "Cancel");
    dialog.add_response("rename", "Rename");
    dialog.set_response_appearance("rename", adw::ResponseAppearance::Suggested);
    dialog.set_default_response(Some("rename"));
    dialog.set_close_response("cancel");
    dialog.set_extra_child(Some(&entry));
    {
        let conversations = conversations.clone();
        let current_id = current_id.clone();
        let sidebar = sidebar.clone();
        let entry = entry.clone();
        adw::prelude::AlertDialogExt::connect_response(
            &dialog,
            None,
            move |dialog: &adw::AlertDialog, response: &str| {
                if response == "rename" {
                    let title = entry.text().trim().to_string();
                    if !title.is_empty() {
                        let renamed = {
                            let mut items = conversations.lock().unwrap();
                            match items.iter_mut().find(|conversation| conversation.id == id) {
                                Some(conversation) => {
                                    conversation.title = title;
                                    conversation.touch();
                                    let _ = store::save(conversation);
                                    true
                                }
                                None => false,
                            }
                        };
                        if renamed {
                            refresh_sidebar(&sidebar, &conversations, &current_id);
                        }
                    }
                }
                dialog.close();
            },
        );
    }
    dialog.present(Some(window));
}

/// Delete confirmation shared by the header menu and the sidebar row menu.
#[allow(clippy::too_many_arguments)]
fn delete_conversation_ui(
    window: &adw::ApplicationWindow,
    state: &Arc<Mutex<AppState>>,
    conversations: &Arc<Mutex<Vec<store::Conversation>>>,
    current_id: &Arc<Mutex<Option<String>>>,
    sidebar: &gtk4::ListBox,
    chat: &renderer::ChatRenderer,
    meter: &ContextMeter,
    pending: &Arc<Mutex<Vec<PendingAttachment>>>,
    tray: &gtk4::Box,
    scroller: &gtk4::ScrolledWindow,
    details: &ChatDetails,
    model_dropdown: &gtk4::DropDown,
    indexer: &search::Indexer,
    id: String,
) {
    let is_current = current_id.lock().unwrap().as_deref() == Some(id.as_str());
    if is_current
        && state
            .lock()
            .map(|state| state.is_generating)
            .unwrap_or(false)
    {
        return;
    }
    let title = {
        let items = conversations.lock().unwrap();
        match items.iter().find(|conversation| conversation.id == id) {
            Some(conversation) if !conversation.title.is_empty() => conversation.title.clone(),
            _ => "this conversation".to_string(),
        }
    };

    let dialog = adw::AlertDialog::new(
        Some("Delete Conversation?"),
        Some(&format!("“{title}” will be permanently deleted.")),
    );
    dialog.add_response("cancel", "Cancel");
    dialog.add_response("delete", "Delete");
    dialog.set_response_appearance("delete", adw::ResponseAppearance::Destructive);
    dialog.set_close_response("cancel");
    {
        let conversations = conversations.clone();
        let current_id = current_id.clone();
        let state = state.clone();
        let chat = chat.clone();
        let sidebar = sidebar.clone();
        let meter = meter.clone();
        let pending = pending.clone();
        let tray = tray.clone();
        let scroller = scroller.clone();
        let details = details.clone();
        let model_dropdown = model_dropdown.clone();
        let indexer = indexer.clone();
        adw::prelude::AlertDialogExt::connect_response(
            &dialog,
            None,
            move |dialog: &adw::AlertDialog, response: &str| {
                if response == "delete" {
                    {
                        let mut items = conversations.lock().unwrap();
                        items.retain(|conversation| conversation.id != id);
                    }
                    store::delete(&id);
                    indexer.remove(id.clone());
                    if is_current {
                        *current_id.lock().unwrap() = None;
                        if let Ok(mut state) = state.lock() {
                            state.messages.clear();
                            state.current_assistant.clear();
                        }
                        chat.reset();
                        let limit = state
                            .lock()
                            .map(|state| state.num_ctx)
                            .unwrap_or(settings::DEFAULT_NUM_CTX);
                        meter.reset(limit);
                        sidebar.unselect_all();
                        pending.lock().unwrap().clear();
                        refresh_attachment_tray(&tray, &scroller, &pending);
                    }
                    refresh_sidebar(&sidebar, &conversations, &current_id);
                    refresh_chat_details(
                        &details,
                        &state,
                        &conversations,
                        &current_id,
                        &model_dropdown,
                        &chat,
                    );
                }
                dialog.close();
            },
        );
    }
    dialog.present(Some(window));
}

#[derive(Clone, Copy)]
enum DownloadFormat {
    Markdown,
    Json,
}

/// Save one conversation to a file chosen by the user.
fn download_conversation(
    window: &adw::ApplicationWindow,
    conversations: &Arc<Mutex<Vec<store::Conversation>>>,
    id: &str,
    format: DownloadFormat,
) {
    let conversation = {
        let items = conversations.lock().unwrap();
        items
            .iter()
            .find(|conversation| conversation.id == id)
            .cloned()
    };
    let Some(conversation) = conversation else {
        return;
    };
    let (bytes, extension, title) = match format {
        DownloadFormat::Markdown => (
            conversation.to_markdown().into_bytes(),
            "md",
            "Save conversation as Markdown",
        ),
        DownloadFormat::Json => (
            serde_json::to_vec_pretty(&conversation).unwrap_or_default(),
            "json",
            "Save conversation as JSON",
        ),
    };
    let file_name = format!("{}.{}", export_name(&conversation.title), extension);

    let dialog = gtk4::FileDialog::new();
    dialog.set_title(title);
    dialog.set_initial_name(Some(&file_name));
    let window = window.clone();
    gtk4::glib::spawn_future_local(async move {
        let file = match dialog.save_future(Some(&window)).await {
            Ok(file) => file,
            Err(_) => return,
        };
        if let Err(error) = file.replace_contents(
            &bytes,
            None,
            false,
            gtk4::gio::FileCreateFlags::REPLACE_DESTINATION,
            None::<&gtk4::gio::Cancellable>,
        ) {
            let alert = adw::AlertDialog::new(
                Some("Could not save conversation"),
                Some(&error.to_string()),
            );
            alert.add_response("ok", "OK");
            alert.set_close_response("ok");
            alert.present(Some(&window));
        }
    });
}

/// Turn a conversation title into a safe, readable file name stem.
fn export_name(title: &str) -> String {
    let mut name: String = title
        .chars()
        .map(|character| {
            if character.is_alphanumeric() || character == '-' || character == '_' {
                character
            } else {
                '-'
            }
        })
        .collect();
    while name.contains("--") {
        name = name.replace("--", "-");
    }
    let name = name.trim_matches('-');
    if name.is_empty() {
        "conversation".to_string()
    } else {
        name.chars().take(60).collect()
    }
}

/// File picker for images and text files, used by the composer's "+" menu.
fn pick_attachments(
    window: &adw::ApplicationWindow,
    pending: &Arc<Mutex<Vec<PendingAttachment>>>,
    tray: &gtk4::Box,
    scroller: &gtk4::ScrolledWindow,
) {
    let dialog = gtk4::FileDialog::new();
    dialog.set_title("Attach files");
    dialog.set_accept_label(Some("Attach"));

    let filter = gtk4::FileFilter::new();
    filter.set_name(Some("Images and text files"));
    filter.add_mime_type("image/*");
    filter.add_mime_type("text/*");
    filter.add_mime_type("application/json");
    filter.add_mime_type("application/xml");
    let all = gtk4::FileFilter::new();
    all.set_name(Some("All files"));
    all.add_pattern("*");

    let filters = gtk4::gio::ListStore::new::<gtk4::FileFilter>();
    filters.append(&filter);
    filters.append(&all);
    dialog.set_filters(Some(&filters));
    dialog.set_default_filter(Some(&filter));

    let window_for_open = window.clone();
    let window = window.clone();
    let pending = pending.clone();
    let tray = tray.clone();
    let scroller = scroller.clone();
    gtk4::glib::spawn_future_local(async move {
        let files = dialog.open_multiple_future(Some(&window_for_open)).await;
        let Ok(list) = files else {
            return;
        };
        let mut error = None;
        for index in 0..list.n_items() {
            let Some(item) = list.item(index) else {
                continue;
            };
            let Ok(file) = item.downcast::<gtk4::gio::File>() else {
                continue;
            };
            match pending_from_file(&file) {
                Ok(attachment) => add_pending(&window, &pending, &tray, &scroller, attachment),
                Err(message) => error = Some(message),
            }
        }
        if let Some(message) = error {
            show_attachment_error(&window, &message);
        }
    });
}

/// Rebuild the WebView log from stored history. Assistant answers use the
/// performance stored with them; answers from before metrics were saved, or
/// that were never measured, fall back to estimated token counts.
fn replay_history(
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

/// URL used by the WebView to fetch a stored attachment. The name is validated
/// by `store::attachment_path`, which also rejects traversal.
fn attachment_url(conversation_id: &str, name: &str) -> Option<String> {
    store::attachment_path(conversation_id, name)?;
    Some(format!("app://bundle/attachment/{conversation_id}/{name}"))
}

/// Base64-encode the images of one stored message for Ollama. Missing files are
/// skipped instead of failing the whole request.
fn request_images(conversation_id: &str, names: &[String]) -> Option<Vec<String>> {
    if names.is_empty() {
        return None;
    }
    let images: Vec<String> = names
        .iter()
        .filter_map(|name| {
            let path = store::attachment_path(conversation_id, name)?;
            let bytes = std::fs::read(path).ok()?;
            Some(gtk4::glib::base64_encode(&bytes).to_string())
        })
        .collect();
    if images.is_empty() {
        None
    } else {
        Some(images)
    }
}

/// Fence a file body with a marker that cannot collide with its contents.
fn fenced_block(text: &str) -> String {
    let fence = if text.contains("```") { "~~~~" } else { "```" };
    format!("{fence}\n{text}\n{fence}")
}

/// The bodies of the text attachments inlined into a stored user message,
/// in order, as `(display name, body)` pairs. This mirrors the format
/// written at send time (`Attached file: <name>` followed by a fenced
/// block), which is the only place a text attachment's body is kept.
fn attached_file_bodies(content: &str) -> Vec<(String, String)> {
    const HEADER: &str = "Attached file: ";
    let mut blocks = Vec::new();
    let mut rest = content;
    while let Some(start) = rest.find(HEADER) {
        let after_header = &rest[start + HEADER.len()..];
        let Some(name_end) = after_header.find("\n\n") else {
            break;
        };
        let name = &after_header[..name_end];
        let fenced = &after_header[name_end + 2..];
        let Some(fence_end) = fenced.find('\n') else {
            break;
        };
        let fence = &fenced[..fence_end];
        if fence != "```" && fence != "~~~~" {
            // Not a block we wrote (e.g. the user's own words); keep
            // scanning after this mention.
            rest = after_header;
            continue;
        }
        let body_and_rest = &fenced[fence_end + 1..];
        let closing = format!("\n{fence}");
        let Some(end) = body_and_rest.find(&closing) else {
            break;
        };
        blocks.push((name.to_string(), body_and_rest[..end].to_string()));
        rest = &body_and_rest[end + closing.len()..];
    }
    blocks
}

/// The `position`-th inlined text attachment of a stored user message.
fn attached_file_at(content: &str, position: usize) -> Option<(String, String)> {
    attached_file_bodies(content).into_iter().nth(position)
}

/// Build a pending attachment from a local file. Images are kept as their
/// original bytes when GDK can decode them; everything else must be small UTF-8
/// text.
fn pending_from_file(file: &gtk4::gio::File) -> Result<PendingAttachment, String> {
    let path = file
        .path()
        .ok_or_else(|| "Only local files can be attached.".to_string())?;
    let display_name = file
        .basename()
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_else(|| "Attachment".to_string());
    let extension = path
        .extension()
        .map(|extension| extension.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    let known_image = matches!(
        extension.as_str(),
        "png" | "jpg" | "jpeg" | "webp" | "gif" | "avif"
    );

    let metadata = std::fs::metadata(&path)
        .map_err(|error| format!("Could not read {display_name}: {error}"))?;
    let limit = if known_image {
        MAX_IMAGE_ATTACHMENT
    } else {
        MAX_TEXT_ATTACHMENT
    };
    if metadata.len() > limit as u64 {
        return Err(if known_image {
            format!("{display_name} is larger than 16 MiB.")
        } else {
            format!("{display_name} is larger than 1 MiB.")
        });
    }
    let bytes =
        std::fs::read(&path).map_err(|error| format!("Could not read {display_name}: {error}"))?;

    if known_image {
        match gtk4::gdk::Texture::from_filename(&path) {
            Ok(texture) => {
                return Ok(PendingAttachment::image(
                    display_name,
                    bytes,
                    texture,
                    extension,
                ));
            }
            Err(_) => return Err(format!("{display_name} could not be decoded as an image.")),
        }
    }

    // Unknown extension that GDK still decodes (e.g. BMP): re-encode as PNG.
    if let Ok(texture) = gtk4::gdk::Texture::from_filename(&path) {
        let png = texture.save_to_png_bytes().as_ref().to_vec();
        return Ok(PendingAttachment::image(
            display_name,
            png,
            texture,
            "png".to_string(),
        ));
    }

    let text =
        String::from_utf8(bytes).map_err(|_| format!("{display_name} is not valid UTF-8 text."))?;
    Ok(PendingAttachment::text(display_name, text))
}

fn show_attachment_error(window: &adw::ApplicationWindow, message: &str) {
    let alert = adw::AlertDialog::new(Some("Attachment"), Some(message));
    alert.add_response("ok", "OK");
    alert.set_close_response("ok");
    alert.present(Some(window));
}

/// Resolve a preview request against the current conversation and show it.
/// Text bodies are recovered from the stored message; images are loaded
/// from their stored blobs.
fn show_attachment_preview(
    window: &adw::ApplicationWindow,
    conversations: &Arc<Mutex<Vec<store::Conversation>>>,
    current_id: &Arc<Mutex<Option<String>>>,
    index: usize,
    kind: renderer::PreviewKind,
    position: usize,
) {
    use renderer::PreviewKind;

    enum Resolved {
        Text { name: String, body: String },
        Image { path: std::path::PathBuf },
    }

    let resolved = {
        let Some(id) = current_id.lock().unwrap().clone() else {
            return;
        };
        let items = conversations.lock().unwrap();
        let Some(conversation) = items.iter().find(|conversation| conversation.id == id) else {
            return;
        };
        let Some(message) = conversation.messages.get(index) else {
            return;
        };
        match kind {
            PreviewKind::Text => {
                let Some(name) = message.files.get(position).cloned() else {
                    return;
                };
                match attached_file_at(&message.content, position) {
                    Some((_, body)) => Resolved::Text { name, body },
                    None => {
                        drop(items);
                        show_attachment_error(
                            window,
                            &format!("{name} could not be read from the stored message."),
                        );
                        return;
                    }
                }
            }
            PreviewKind::Image => {
                let Some(name) = message.images.get(position) else {
                    return;
                };
                let Some(path) = store::attachment_path(&conversation.id, name) else {
                    return;
                };
                Resolved::Image { path }
            }
        }
    };

    match resolved {
        Resolved::Text { name, body } => show_text_file_preview(window, &name, &body),
        Resolved::Image { path } => show_image_preview(window, &path),
    }
}

/// Dialog shell shared by the attachment previews: title bar over the
/// given content, twice the original 640×480 preview size. There is no
/// Close button; Esc dismisses the dialog.
fn preview_dialog(
    window: &adw::ApplicationWindow,
    title: &str,
    content: &gtk4::Widget,
    header_start: Option<&gtk4::Widget>,
) {
    let toolbar = adw::ToolbarView::new();
    let header = adw::HeaderBar::new();
    if let Some(start) = header_start {
        header.pack_start(start);
    }
    toolbar.add_top_bar(&header);
    toolbar.set_content(Some(content));

    let dialog = adw::Dialog::builder()
        .title(title.to_string())
        .content_width(1280)
        .content_height(960)
        .child(&toolbar)
        .build();
    dialog.present(Some(window));
}

fn show_text_file_preview(window: &adw::ApplicationWindow, name: &str, body: &str) {
    let buffer = gtk4::TextBuffer::new(None);
    buffer.set_text(body);
    let view = gtk4::TextView::with_buffer(&buffer);
    view.set_editable(false);
    view.set_cursor_visible(false);
    view.set_monospace(true);
    view.set_wrap_mode(gtk4::WrapMode::WordChar);
    view.set_top_margin(12);
    view.set_bottom_margin(12);
    view.set_left_margin(12);
    view.set_right_margin(12);

    let scroller = gtk4::ScrolledWindow::new();
    scroller.set_policy(gtk4::PolicyType::Automatic, gtk4::PolicyType::Automatic);
    scroller.set_child(Some(&view));

    preview_dialog(window, name, scroller.upcast_ref(), None);
}

/// An image widget zoomable over its full range: it draws its texture at
/// `zoom` × intrinsic size (centered), so wrapping it in a scroller gives
/// scroll-to-pan for free. A plain `gtk4::Picture` cannot do the zoom-out
/// half of that range.
mod zoomable_image {
    mod imp {
        // The glib macros expand to `glib::` paths; bring the re-export
        // into scope instead of depending on the glib crate directly.
        use gtk4::glib;
        use gtk4::prelude::*;
        use gtk4::subclass::prelude::*;
        use std::cell::{Cell, RefCell};

        #[derive(Default)]
        pub struct ZoomableImage {
            pub texture: RefCell<Option<gtk4::gdk::Texture>>,
            pub zoom: Cell<f64>,
        }

        #[gtk4::glib::object_subclass]
        impl ObjectSubclass for ZoomableImage {
            const NAME: &'static str = "MaimakterionZoomableImage";
            type Type = super::ZoomableImage;
            type ParentType = gtk4::DrawingArea;
            type Interfaces = (gtk4::Accessible, gtk4::Buildable);
        }

        impl ObjectImpl for ZoomableImage {}

        impl WidgetImpl for ZoomableImage {
            fn snapshot(&self, snapshot: &gtk4::Snapshot) {
                let Some(texture) = self.texture.borrow().clone() else {
                    return;
                };
                let scale = self.zoom.get();
                let w = (texture.width().max(1) as f64 * scale).round().max(1.0) as f32;
                let h = (texture.height().max(1) as f64 * scale).round().max(1.0) as f32;
                let obj = self.obj();
                let x = ((obj.width() as f32 - w) / 2.0).max(0.0);
                let y = ((obj.height() as f32 - h) / 2.0).max(0.0);
                snapshot.append_texture(&texture, &gtk4::graphene::Rect::new(x, y, w, h));
            }
        }

        impl DrawingAreaImpl for ZoomableImage {}

        impl AccessibleImpl for ZoomableImage {}

        impl BuildableImpl for ZoomableImage {}
    }

    gtk4::glib::wrapper! {
        pub struct ZoomableImage(ObjectSubclass<imp::ZoomableImage>)
            @extends gtk4::DrawingArea, gtk4::Widget,
            @implements gtk4::Accessible, gtk4::Buildable, gtk4::ConstraintTarget;
    }
}

impl zoomable_image::ZoomableImage {
    fn new(texture: &gtk4::gdk::Texture) -> Self {
        let image: Self = gtk4::glib::Object::builder().build();
        *image.imp().texture.borrow_mut() = Some(texture.clone());
        image.set_zoom(1.0);
        image
    }

    fn zoom(&self) -> f64 {
        self.imp().zoom.get()
    }

    fn set_zoom(&self, zoom: f64) {
        let zoom = zoom.clamp(0.01, 32.0);
        self.imp().zoom.set(zoom);
        let texture = self.imp().texture.borrow();
        if let Some(texture) = texture.as_ref() {
            self.set_size_request(
                (texture.width().max(1) as f64 * zoom).round().max(1.0) as i32,
                (texture.height().max(1) as f64 * zoom).round().max(1.0) as i32,
            );
        }
        self.queue_draw();
    }
}

fn show_image_preview(window: &adw::ApplicationWindow, path: &std::path::Path) {
    use zoomable_image::ZoomableImage as ZoomableImageWidget;

    let texture = match gtk4::gdk::Texture::from_filename(path) {
        Ok(texture) => texture,
        Err(error) => {
            show_attachment_error(window, &format!("This image could not be opened: {error}"));
            return;
        }
    };
    let intrinsic_w = texture.width().max(1);
    let intrinsic_h = texture.height().max(1);

    let image = ZoomableImageWidget::new(&texture);
    image.set_halign(gtk4::Align::Center);
    image.set_valign(gtk4::Align::Center);

    let scroller = gtk4::ScrolledWindow::new();
    scroller.set_policy(gtk4::PolicyType::Automatic, gtk4::PolicyType::Automatic);
    scroller.set_child(Some(&image));

    let zoom_label = gtk4::Label::new(Some("100%"));
    zoom_label.set_width_chars(5);
    zoom_label.set_justify(gtk4::Justification::Center);

    let apply_zoom = {
        let image = image.clone();
        let zoom_label = zoom_label.clone();
        Rc::new(move |next: f64| {
            image.set_zoom(next);
            zoom_label.set_text(&format!("{}%", (image.zoom() * 100.0).round() as i64));
        })
    };

    let fit_zoom = {
        let scroller = scroller.clone();
        let apply_zoom = apply_zoom.clone();
        move || {
            let (viewport_w, viewport_h) = (scroller.width(), scroller.height());
            if viewport_w > 0 && viewport_h > 0 {
                apply_zoom(
                    (viewport_w as f64 / intrinsic_w as f64)
                        .min(viewport_h as f64 / intrinsic_h as f64),
                );
            }
        }
    };

    // First map: the scroller has its real allocation, so fit to it rather
    // than guessing from the requested dialog size (which the window may
    // have capped).
    {
        let fit_zoom = fit_zoom.clone();
        let image_for_map = image.clone();
        let fitted = std::cell::Cell::new(false);
        image.connect_map(move |_| {
            if !fitted.get() {
                let before = image_for_map.zoom();
                fit_zoom();
                if image_for_map.zoom() != before {
                    fitted.set(true);
                }
            }
        });
    }

    let zoom_out = gtk4::Button::from_icon_name("zoom-out-symbolic");
    zoom_out.set_tooltip_text(Some("Zoom out"));
    {
        let apply_zoom = apply_zoom.clone();
        let image = image.clone();
        zoom_out.connect_clicked(move |_| apply_zoom(image.zoom() / 1.25));
    }
    let zoom_in = gtk4::Button::from_icon_name("zoom-in-symbolic");
    zoom_in.set_tooltip_text(Some("Zoom in"));
    {
        let apply_zoom = apply_zoom.clone();
        let image = image.clone();
        zoom_in.connect_clicked(move |_| apply_zoom(image.zoom() * 1.25));
    }
    let fit_button = gtk4::Button::with_label("Fit");
    fit_button.set_tooltip_text(Some("Fit to window"));
    fit_button.connect_clicked(move |_| fit_zoom());

    let controls = gtk4::Box::new(gtk4::Orientation::Horizontal, 4);
    controls.append(&zoom_out);
    controls.append(&zoom_label);
    controls.append(&zoom_in);
    controls.append(&fit_button);

    preview_dialog(
        window,
        "Attached image",
        scroller.upcast_ref(),
        Some(controls.upcast_ref()),
    );
}

fn add_pending(
    window: &adw::ApplicationWindow,
    pending: &Arc<Mutex<Vec<PendingAttachment>>>,
    tray: &gtk4::Box,
    scroller: &gtk4::ScrolledWindow,
    attachment: PendingAttachment,
) {
    {
        let mut items = pending.lock().unwrap();
        if items.len() >= MAX_ATTACHMENTS {
            drop(items);
            show_attachment_error(
                window,
                &format!("You can attach at most {MAX_ATTACHMENTS} files per message."),
            );
            return;
        }
        items.push(attachment);
    }
    refresh_attachment_tray(tray, scroller, pending);
}

fn refresh_attachment_tray(
    tray: &gtk4::Box,
    scroller: &gtk4::ScrolledWindow,
    pending: &Arc<Mutex<Vec<PendingAttachment>>>,
) {
    while let Some(child) = tray.first_child() {
        tray.remove(&child);
    }
    let items = pending.lock().unwrap();
    scroller.set_visible(!items.is_empty());

    for attachment in items.iter() {
        let chip = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
        chip.add_css_class("attachment-chip");

        match &attachment.kind {
            PendingKind::Image { texture, .. } => {
                let picture = gtk4::Picture::for_paintable(texture);
                picture.set_content_fit(gtk4::ContentFit::Cover);
                picture.set_size_request(40, 40);
                chip.append(&picture);
            }
            PendingKind::Text(_) => {
                let icon = gtk4::Image::from_icon_name("text-x-generic-symbolic");
                icon.set_pixel_size(24);
                chip.append(&icon);
            }
        }

        let label = gtk4::Label::new(Some(&attachment.display_name));
        label.set_ellipsize(gtk4::pango::EllipsizeMode::Middle);
        label.set_max_width_chars(18);
        chip.append(&label);

        let remove = gtk4::Button::from_icon_name("window-close-symbolic");
        remove.add_css_class("flat");
        remove.set_tooltip_text(Some("Remove attachment"));
        {
            let id = attachment.id.clone();
            let pending = pending.clone();
            let tray = tray.clone();
            let scroller = scroller.clone();
            remove.connect_clicked(move |_| {
                pending
                    .lock()
                    .unwrap()
                    .retain(|attachment| attachment.id != id);
                refresh_attachment_tray(&tray, &scroller, &pending);
            });
        }
        chip.append(&remove);
        tray.append(&chip);
    }
}

/// Names currently shown in the model dropdown, skipping placeholder rows.
fn model_names(dropdown: &gtk4::DropDown) -> Vec<String> {
    let Some(model) = dropdown.model() else {
        return Vec::new();
    };
    let mut names = Vec::new();
    for index in 0..model.n_items() {
        let Some(item) = model.item(index) else {
            continue;
        };
        let Ok(string) = item.downcast::<gtk4::StringObject>() else {
            continue;
        };
        let name = string.string().to_string();
        if name.is_empty()
            || name.starts_with("No models")
            || name.starts_with("Loading")
            || name.starts_with("Error")
        {
            continue;
        }
        names.push(name);
    }
    names
}

fn selected_model(dropdown: &gtk4::DropDown) -> Option<String> {
    let item = dropdown.selected_item()?;
    let string = item.downcast::<gtk4::StringObject>().ok()?;
    let name = string.string().to_string();
    if name.is_empty()
        || name.starts_with("No models")
        || name.starts_with("Loading")
        || name.starts_with("Error")
    {
        return None;
    }
    Some(name)
}

fn select_model(dropdown: &gtk4::DropDown, name: &str) {
    let Some(model) = dropdown.model() else {
        return;
    };
    for index in 0..model.n_items() {
        let Some(item) = model.item(index) else {
            continue;
        };
        let Ok(string) = item.downcast::<gtk4::StringObject>() else {
            continue;
        };
        if string.string() == name {
            dropdown.set_selected(index);
            return;
        }
    }
}

struct SidebarEntry {
    id: String,
    title: String,
    pinned: bool,
}

/// Position of `row` among the conversation rows of `list`. Unlike
/// `ListBoxRow::index`, this ignores filtering and section headers, so it lines
/// up with the conversations vector that `refresh_sidebar` renders from.
fn row_position(list: &gtk4::ListBox, row: &gtk4::ListBoxRow) -> Option<usize> {
    let target = row.clone().upcast::<gtk4::Widget>();
    let mut index = 0usize;
    let mut child = list.first_child();
    while let Some(current) = child {
        if current == target {
            return Some(index);
        }
        if !current.has_css_class("sidebar-section-row") {
            index += 1;
        }
        child = current.next_sibling();
    }
    None
}

/// Snapshot of the conversation ids for a reconcile or rebuild pass. Only ids
/// cross the thread boundary; the indexer reads each body from disk as it
/// reaches it, so the whole corpus is never copied at once.
fn conversation_ids(conversations: &Arc<Mutex<Vec<store::Conversation>>>) -> Vec<String> {
    conversations
        .lock()
        .unwrap()
        .iter()
        .map(|conversation| conversation.id.clone())
        .collect()
}

/// Select the sidebar row for one conversation. Rows are rendered in the same
/// sorted order as the conversations vector, so the sorted position of the id
/// is the position of its row.
fn select_sidebar_row(
    list: &gtk4::ListBox,
    conversations: &Arc<Mutex<Vec<store::Conversation>>>,
    id: &str,
) {
    let index = {
        let mut items = conversations.lock().unwrap();
        store::Conversation::sort(&mut items);
        match items.iter().position(|conversation| conversation.id == id) {
            Some(index) => index,
            None => return,
        }
    };
    let mut position = 0usize;
    let mut child = list.first_child();
    while let Some(current) = child {
        if !current.has_css_class("sidebar-section-row") {
            if position == index {
                if let Ok(row) = current.downcast::<gtk4::ListBoxRow>() {
                    list.select_row(Some(&row));
                }
                return;
            }
            position += 1;
        }
        child = current.next_sibling();
    }
}

/// Build a menu item that activates a string-parameterized window action with
/// the conversation id as its target.
fn sidebar_menu_item(label: &str, action: &str, id: &str) -> gtk4::gio::MenuItem {
    let item = gtk4::gio::MenuItem::new(Some(label), Some(action));
    item.set_attribute_value("target", Some(&gtk4::glib::Variant::from(id)));
    item
}

/// Rebuild the sidebar from the conversation list. Pinned conversations come
/// first, then the most recent activity. A row's index therefore matches the
/// vector index.
///
/// Rows are built from a snapshot taken under the lock. Widget changes must
/// happen after the lock is released: `gtk_list_box_select_row` and removing a
/// selected row emit `row-selected` synchronously, and that handler locks the
/// same conversations mutex, which would otherwise deadlock the UI thread.
fn refresh_sidebar(
    list: &gtk4::ListBox,
    conversations: &Arc<Mutex<Vec<store::Conversation>>>,
    current_id: &Arc<Mutex<Option<String>>>,
) {
    let (current, entries) = {
        let mut items = conversations.lock().unwrap();
        store::Conversation::sort(&mut items);
        let entries: Vec<SidebarEntry> = items
            .iter()
            .map(|conversation| SidebarEntry {
                id: conversation.id.clone(),
                title: if conversation.title.is_empty() {
                    "New conversation".to_string()
                } else {
                    conversation.title.clone()
                },
                pinned: conversation.pinned,
            })
            .collect();
        let current = current_id.lock().unwrap().clone();
        (current, entries)
    };

    while let Some(child) = list.first_child() {
        list.remove(&child);
    }

    if entries.is_empty() {
        let label = gtk4::Label::new(Some("No conversations yet"));
        label.add_css_class("dim-label");
        label.set_halign(gtk4::Align::Start);
        label.set_margin_top(12);
        label.set_margin_bottom(12);
        label.set_margin_start(12);
        label.set_margin_end(12);
        let row = gtk4::ListBoxRow::new();
        row.set_child(Some(&label));
        row.set_selectable(false);
        row.set_activatable(false);
        list.append(&row);
        return;
    }

    let pinned: Vec<&SidebarEntry> = entries.iter().filter(|entry| entry.pinned).collect();
    let recent: Vec<&SidebarEntry> = entries.iter().filter(|entry| !entry.pinned).collect();
    let pinned_expanded = PINNED_EXPANDED.load(std::sync::atomic::Ordering::Relaxed);

    // Pinned conversations live in a section that starts collapsed, so the
    // list stays short until it is opened.
    if !pinned.is_empty() {
        let header = gtk4::Box::new(gtk4::Orientation::Horizontal, 4);
        header.set_margin_top(6);
        header.set_margin_bottom(2);
        header.set_margin_start(6);

        let toggle = gtk4::Button::new();
        toggle.add_css_class("flat");
        toggle.set_icon_name(if pinned_expanded {
            "go-down-symbolic"
        } else {
            "go-next-symbolic"
        });
        toggle.set_tooltip_text(Some(if pinned_expanded {
            "Collapse pinned conversations"
        } else {
            "Expand pinned conversations"
        }));
        let label = gtk4::Label::new(Some(&format!("Pinned ({})", pinned.len())));
        label.add_css_class("sidebar-section-label");
        label.add_css_class("dim-label");
        toggle.set_child(Some(&label));

        header.append(&toggle);

        let section = gtk4::ListBoxRow::new();
        section.add_css_class("sidebar-section-row");
        section.set_child(Some(&header));
        section.set_selectable(false);
        section.set_activatable(false);
        list.append(&section);

        {
            let list = list.clone();
            let conversations = conversations.clone();
            let current_id = current_id.clone();
            toggle.connect_clicked(move |_| {
                let expanded = PINNED_EXPANDED.load(std::sync::atomic::Ordering::Relaxed);
                PINNED_EXPANDED.store(!expanded, std::sync::atomic::Ordering::Relaxed);
                refresh_sidebar(&list, &conversations, &current_id);
            });
        }

        // Rows are always present; the filter hides them while the section is
        // collapsed so search still finds pinned conversations.
        for entry in &pinned {
            append_sidebar_row(list, entry, &current);
        }

        if !recent.is_empty() {
            let label = gtk4::Label::new(Some("Recent"));
            label.add_css_class("sidebar-section-label");
            label.add_css_class("dim-label");
            label.set_halign(gtk4::Align::Start);
            label.set_margin_top(8);
            label.set_margin_bottom(2);
            label.set_margin_start(12);
            let section = gtk4::ListBoxRow::new();
            section.add_css_class("sidebar-section-row");
            section.set_child(Some(&label));
            section.set_selectable(false);
            section.set_activatable(false);
            list.append(&section);
        }
    }

    for entry in &recent {
        append_sidebar_row(list, entry, &current);
    }
    list.invalidate_filter();
}

/// One compact conversation row. Section headers are the only rows with a
/// subtitle-free layout, so titles get the full width.
fn append_sidebar_row(list: &gtk4::ListBox, entry: &SidebarEntry, current: &Option<String>) {
    let row = adw::ActionRow::new();
    row.set_title(&entry.title);
    row.set_tooltip_text(Some(&entry.title));
    if entry.pinned {
        row.add_css_class("pinned-row");
    }

    let actions = gtk4::MenuButton::new();
    actions.set_icon_name("view-more-symbolic");
    actions.add_css_class("flat");
    actions.add_css_class("sidebar-actions-button");
    actions.set_valign(gtk4::Align::Center);
    actions.set_tooltip_text(Some("Conversation actions"));
    {
        let menu = gtk4::gio::Menu::new();

        let download = gtk4::gio::Menu::new();
        download.append_item(&sidebar_menu_item(
            "Download as Markdown",
            "win.sidebar-download-md",
            &entry.id,
        ));
        download.append_item(&sidebar_menu_item(
            "Download as JSON",
            "win.sidebar-download-json",
            &entry.id,
        ));
        menu.append_section(None, &download);

        let manage = gtk4::gio::Menu::new();
        manage.append_item(&sidebar_menu_item(
            if entry.pinned { "Unpin" } else { "Pin" },
            "win.sidebar-pin",
            &entry.id,
        ));
        manage.append_item(&sidebar_menu_item(
            "Rename",
            "win.sidebar-rename",
            &entry.id,
        ));
        manage.append_item(&sidebar_menu_item(
            "Delete",
            "win.sidebar-delete",
            &entry.id,
        ));
        menu.append_section(None, &manage);

        actions.set_menu_model(Some(&menu));
    }
    row.add_suffix(&actions);

    list.append(&row);
    if current.as_deref() == Some(entry.id.as_str()) {
        list.select_row(Some(&row));
    }
}

/// Fetch `/api/show` capabilities for a model. Failure simply means the Think
/// toggle stays disabled; it is not worth an error banner.
fn request_capabilities(tx: async_channel::Sender<UiEvent>, ollama_url: String, model: String) {
    std::thread::spawn(move || {
        let rt = match tokio::runtime::Runtime::new() {
            Ok(rt) => rt,
            Err(_) => return,
        };
        rt.block_on(async move {
            let client = reqwest::Client::new();
            let url = format!("{}/api/show", ollama_url);
            let (supports_thinking, supports_vision) = {
                let body = ShowRequest { model: &model };
                match client.post(&url).json(&body).send().await {
                    Ok(resp) if resp.status().is_success() => {
                        match resp.json::<ShowResponse>().await {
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
                        }
                    }
                    _ => (false, false),
                }
            };
            let _ = tx.send_blocking(UiEvent::CapabilitiesLoaded {
                model,
                supports_thinking,
                supports_vision,
            });
        });
    });
}

/// Fetch `/api/tags` and publish the model list. Reused when the URL changes
/// in Preferences.
fn request_models(tx: async_channel::Sender<UiEvent>, ollama_url: String) {
    std::thread::spawn(move || {
        let rt = match tokio::runtime::Runtime::new() {
            Ok(rt) => rt,
            Err(e) => {
                let _ = tx.send_blocking(UiEvent::ModelsError(format!("tokio runtime: {}", e)));
                return;
            }
        };
        rt.block_on(async {
            let url = format!("{}/api/tags", ollama_url);
            let client = reqwest::Client::new();
            match client.get(&url).send().await {
                Ok(resp) => {
                    if !resp.status().is_success() {
                        let _ = tx
                            .send_blocking(UiEvent::ModelsError(format!("HTTP {}", resp.status())));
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
                            let _ = tx.send_blocking(UiEvent::ModelsLoaded(names));
                        }
                        Err(e) => {
                            let _ = tx
                                .send_blocking(UiEvent::ModelsError(format!("parse error: {}", e)));
                        }
                    }
                }
                Err(e) => {
                    let _ = tx.send_blocking(UiEvent::ModelsError(format!("connect error: {}", e)));
                }
            }
        });
    });
}

/// Run one `/api/chat` request against the current history. The caller is
/// responsible for adding the user message and showing the streaming bubble.
fn spawn_chat(
    tx: async_channel::Sender<UiEvent>,
    state: Arc<Mutex<AppState>>,
    model_name: String,
    conversation_id: Option<String>,
    request_id: u64,
) {
    std::thread::spawn(move || {
        let rt = match tokio::runtime::Runtime::new() {
            Ok(rt) => rt,
            Err(e) => {
                let _ = tx.send_blocking(UiEvent::ChatError {
                    request_id,
                    message: format!("tokio runtime: {}", e),
                });
                return;
            }
        };
        rt.block_on(async {
            let started = std::time::Instant::now();
            let mut first_any_token_secs: Option<f64> = None;
            let mut first_content_token_secs: Option<f64> = None;
            let (ollama_url, num_ctx, messages_snapshot, cancel_flag, think) = {
                let s = state.lock().unwrap();
                // Only send `think:false` when the model understands it and
                // the user turned it off; otherwise keep Ollama's default.
                let think = if s.supports_thinking && !s.think {
                    Some(false)
                } else {
                    None
                };
                (
                    s.ollama_url.clone(),
                    s.num_ctx,
                    s.messages.clone(),
                    s.cancel_flag.clone(),
                    think,
                )
            };
            let client = reqwest::Client::new();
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
            let resp = match client.post(&url).json(&req_body).send().await {
                Ok(resp) => resp,
                Err(e) => {
                    let _ = tx.send_blocking(UiEvent::ChatError {
                        request_id,
                        message: format!("request error: {}", e),
                    });
                    return;
                }
            };
            if !resp.status().is_success() {
                let _ = tx.send_blocking(UiEvent::ChatError {
                    request_id,
                    message: format!("HTTP {}", resp.status()),
                });
                return;
            }
            let mut stream = resp.bytes_stream();
            let mut buf = String::new();
            while let Some(item) = stream.next().await {
                if let Ok(cancel) = cancel_flag.lock() {
                    if *cancel {
                        let _ = tx.send_blocking(UiEvent::ChatStopped { request_id });
                        return;
                    }
                }
                match item {
                    Ok(bytes) => {
                        buf.push_str(&String::from_utf8_lossy(&bytes));
                        while let Some(newline) = buf.find('\n') {
                            let line = buf[..newline].trim().to_string();
                            buf = buf[newline + 1..].to_string();
                            if line.is_empty() {
                                continue;
                            }
                            match serde_json::from_str::<ChatStreamChunk>(&line) {
                                Ok(chunk) => {
                                    if let Some(message) = chunk.message {
                                        if let Some(thinking) = message.thinking {
                                            if !thinking.is_empty() {
                                                if first_any_token_secs.is_none() {
                                                    first_any_token_secs =
                                                        Some(started.elapsed().as_secs_f64());
                                                }
                                                let _ = tx.send_blocking(UiEvent::ThinkingToken {
                                                    request_id,
                                                    token: thinking,
                                                });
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
                                                let _ = tx.send_blocking(UiEvent::ChatToken {
                                                    request_id,
                                                    token: content,
                                                });
                                            }
                                        }
                                    }
                                    if chunk.done == Some(true) {
                                        let _ = tx.send_blocking(UiEvent::ChatDone {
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
                                        });
                                        return;
                                    }
                                }
                                Err(error) => {
                                    eprintln!("parse chunk error: {} line={}", error, line);
                                }
                            }
                        }
                    }
                    Err(e) => {
                        let _ = tx.send_blocking(UiEvent::ChatError {
                            request_id,
                            message: format!("stream error: {}", e),
                        });
                        return;
                    }
                }
            }
            let _ = tx.send_blocking(UiEvent::ChatDone {
                request_id,
                metrics: ResponseMetrics {
                    first_any_token_secs,
                    first_content_token_secs,
                    total_elapsed_secs: Some(started.elapsed().as_secs_f64()),
                    ..Default::default()
                },
            });
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_ollama_usage_to_input_output_and_total() {
        let metrics = ResponseMetrics {
            prompt_eval_count: Some(120),
            eval_count: Some(80),
            ..Default::default()
        };

        assert_eq!(metrics.input_tokens(), Some(120));
        assert_eq!(metrics.output_tokens(), Some(80));
        assert_eq!(metrics.total_tokens(), Some(200));
    }

    #[test]
    fn total_tokens_needs_both_counts() {
        let input_only = ResponseMetrics {
            prompt_eval_count: Some(120),
            ..Default::default()
        };
        assert_eq!(input_only.total_tokens(), None);

        let output_only = ResponseMetrics {
            eval_count: Some(80),
            ..Default::default()
        };
        assert_eq!(output_only.total_tokens(), None);
    }

    #[test]
    fn rates_use_nanosecond_durations() {
        let metrics = ResponseMetrics {
            prompt_eval_count: Some(128),
            prompt_eval_duration: Some(256_000_000), // 0.256 s
            eval_count: Some(256),
            eval_duration: Some(2_000_000_000), // 2 s
            ..Default::default()
        };

        assert_eq!(metrics.prompt_tokens_per_second(), Some(500.0));
        assert_eq!(metrics.output_tokens_per_second(), Some(128.0));
        assert_eq!(metrics_prompt_speed(&metrics), Some(500.0));
        assert_eq!(metrics_speed(&metrics), Some(128.0));
    }

    #[test]
    fn rates_ignore_missing_or_zero_durations() {
        let no_duration = ResponseMetrics {
            prompt_eval_count: Some(10),
            eval_count: Some(20),
            ..Default::default()
        };
        assert_eq!(no_duration.prompt_tokens_per_second(), None);
        assert_eq!(no_duration.output_tokens_per_second(), None);

        let zero_duration = ResponseMetrics {
            prompt_eval_count: Some(10),
            prompt_eval_duration: Some(0),
            eval_count: Some(20),
            eval_duration: Some(0),
            ..Default::default()
        };
        assert_eq!(zero_duration.prompt_tokens_per_second(), None);
        assert_eq!(zero_duration.output_tokens_per_second(), None);
    }

    #[test]
    fn speed_falls_back_to_client_measured_span() {
        let metrics = ResponseMetrics {
            eval_count: Some(40),
            first_content_token_secs: Some(1.0),
            total_elapsed_secs: Some(3.0),
            ..Default::default()
        };

        assert_eq!(metrics_speed(&metrics), Some(20.0));
        assert_eq!(metrics_generation_seconds(&metrics), Some(2.0));
    }

    #[test]
    fn parses_final_stream_chunk_stats() {
        let line = r#"{"model":"qwen","created_at":"2026-01-01T00:00:00Z","message":{"role":"assistant","content":""},"done":true,"done_reason":"stop","total_duration":3000000000,"load_duration":1000000000,"prompt_eval_count":42,"prompt_eval_duration":500000000,"eval_count":84,"eval_duration":1500000000}"#;
        let chunk: ChatStreamChunk = serde_json::from_str(line).unwrap();

        assert_eq!(chunk.done, Some(true));
        assert_eq!(chunk.prompt_eval_count, Some(42));
        assert_eq!(chunk.eval_count, Some(84));
        assert_eq!(chunk.total_duration, Some(3_000_000_000));
        assert_eq!(chunk.load_duration, Some(1_000_000_000));
        assert_eq!(chunk.prompt_eval_duration, Some(500_000_000));
        assert_eq!(chunk.eval_duration, Some(1_500_000_000));

        let metrics = ResponseMetrics {
            prompt_eval_count: chunk.prompt_eval_count,
            eval_count: chunk.eval_count,
            total_duration: chunk.total_duration,
            load_duration: chunk.load_duration,
            prompt_eval_duration: chunk.prompt_eval_duration,
            eval_duration: chunk.eval_duration,
            ..Default::default()
        };
        assert_eq!(metrics.total_tokens(), Some(126));
        assert_eq!(metrics.prompt_tokens_per_second(), Some(84.0));
        assert_eq!(metrics.output_tokens_per_second(), Some(56.0));
    }

    #[test]
    fn estimates_tokens_for_ascii_and_dense_scripts() {
        assert_eq!(estimate_tokens("hello"), 2);
        assert_eq!(estimate_tokens("あ"), 1);
        assert_eq!(estimate_tokens(""), 0);
    }

    fn answer(gen_secs: u64, load_ns: u64, total_ns: u64) -> ResponseMetrics {
        ResponseMetrics {
            eval_duration: Some(gen_secs * 1_000_000_000),
            load_duration: Some(load_ns),
            total_duration: Some(total_ns),
            ..Default::default()
        }
    }

    #[test]
    fn model_load_only_counts_real_loads() {
        // Already-resident model: Ollama reports ~1 ms.
        let cached = answer(2, 1_400_000, 3_000_000_000);
        assert_eq!(metrics_model_load_seconds(&cached), None);

        // Exactly at the threshold is still treated as not-a-load.
        let borderline = answer(2, 100_000_000, 3_000_000_000);
        assert_eq!(metrics_model_load_seconds(&borderline), None);

        // Real reload: tens of seconds.
        let loaded = answer(2, 38_000_000_000, 40_000_000_000);
        assert_eq!(metrics_model_load_seconds(&loaded), Some(38.0));

        let unreported = ResponseMetrics::default();
        assert_eq!(metrics_model_load_seconds(&unreported), None);
    }

    #[test]
    fn performance_averages_span_all_answers_and_skip_cached_loads() {
        // Turn 1 loaded the model (38 s); turns 2 and 3 were served from
        // the resident model (~1 ms load reported). The load average must
        // be over turn 1 alone, not dragged down by the cached turns.
        let averages = performance_averages(&[
            answer(2, 38_000_000_000, 40_000_000_000),
            answer(4, 1_400_000, 5_000_000_000),
            answer(6, 900_000, 7_000_000_000),
        ]);

        assert_eq!(averages.measured_answers, 3);
        assert_eq!(averages.model_load_count, 1);
        assert_eq!(averages.model_load_secs, Some(38.0));
        assert_eq!(averages.generation_secs, Some(4.0));
        assert_eq!(averages.total_secs, Some((40.0 + 5.0 + 7.0) / 3.0));
        assert!(averages.has_any());
    }

    #[test]
    fn performance_averages_without_loads_have_no_model_load() {
        let averages = performance_averages(&[answer(2, 1_000_000, 3_000_000_000)]);

        assert_eq!(averages.model_load_count, 0);
        assert_eq!(averages.model_load_secs, None);
        assert_eq!(averages.generation_secs, Some(2.0));
        assert!(averages.has_any());
    }

    #[test]
    fn attached_file_bodies_recovers_inlined_files_in_order() {
        let content = "look at these\n\n\
            Attached file: notes.txt\n\n```\nfirst body\n```\n\n\
            Attached file: code.md\n\n~~~~\n# has ``` fences\n~~~~";

        assert_eq!(
            attached_file_bodies(content),
            vec![
                ("notes.txt".to_string(), "first body".to_string()),
                ("code.md".to_string(), "# has ``` fences".to_string()),
            ]
        );
        assert_eq!(
            attached_file_at(content, 1),
            Some(("code.md".to_string(), "# has ``` fences".to_string()))
        );
        assert_eq!(attached_file_at(content, 2), None);
    }

    #[test]
    fn attached_file_bodies_ignores_plain_mentions() {
        let content = "the Attached file: readme is not a block\n\nno attachments here";
        assert!(attached_file_bodies(content).is_empty());
        assert!(attached_file_bodies("just a prompt").is_empty());
    }

    #[test]
    fn performance_averages_of_nothing_are_empty() {
        let averages = performance_averages(&[]);
        assert_eq!(averages, PerformanceAverages::default());
        assert!(!averages.has_any());

        let unmeasured = performance_averages(&[ResponseMetrics::default()]);
        assert_eq!(unmeasured.measured_answers, 1);
        assert!(!unmeasured.has_any());
    }
}
