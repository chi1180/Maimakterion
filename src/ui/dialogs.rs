//! Modal dialogs: semantic search, rename/delete confirmation and export.

use crate::app::AppState;
use crate::attachments::{PendingAttachment, refresh_attachment_tray};
use crate::formatting::export_name;
use crate::ollama::request_models;
use crate::renderer;
use crate::search;
use crate::settings;
use crate::store;
use crate::ui::chat::ChatView;
use crate::ui::details::{ChatDetails, ContextMeter, refresh_chat_details};
use crate::ui::models::{model_names, select_model};
use crate::ui::sidebar::conversation_ids;
use crate::ui::sidebar::refresh_sidebar;
use gtk4::prelude::*;
use libadwaita as adw;
use libadwaita::prelude::*;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::{Arc, Mutex};

/// Open the semantic search dialog. Typing runs a debounced hybrid search and
/// each result opens its conversation at the matching message.
pub(crate) fn show_search_dialog(
    window: &adw::ApplicationWindow,
    view: &ChatView,
    indexer: &search::Indexer,
) {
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

/// Rename dialog shared by the header menu and the sidebar row menu.
pub(crate) fn rename_conversation_ui(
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
pub(crate) fn delete_conversation_ui(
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
    let is_generating_target = state
        .lock()
        .map(|state| {
            state.is_generating
                && (state.generating_id.as_deref() == Some(id.as_str())
                    || (is_current && state.generating_id.is_none()))
        })
        .unwrap_or(false);
    if is_generating_target {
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
                            // A background answer for another conversation
                            // keeps owning the active request state.
                            if !state.is_generating {
                                state.current_assistant.clear();
                                state.current_thinking.clear();
                                state.generating_id = None;
                            }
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
pub(crate) enum DownloadFormat {
    Markdown,
    Json,
}

/// Save one conversation to a file chosen by the user.
pub(crate) fn download_conversation(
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

#[derive(Clone)]
pub(crate) struct PreferencesContext {
    pub(crate) window: adw::ApplicationWindow,
    pub(crate) state: Arc<Mutex<AppState>>,
    pub(crate) config: Arc<Mutex<settings::Settings>>,
    pub(crate) tx: async_channel::Sender<crate::app::UiEvent>,
    pub(crate) meter: ContextMeter,
    pub(crate) model_dropdown: gtk4::DropDown,
    pub(crate) chat: renderer::ChatRenderer,
    pub(crate) conversations: Arc<Mutex<Vec<store::Conversation>>>,
    pub(crate) current_id: Arc<Mutex<Option<String>>>,
    pub(crate) details: ChatDetails,
    pub(crate) indexer: search::Indexer,
    pub(crate) index_row: Rc<RefCell<Option<adw::ActionRow>>>,
    pub(crate) index_button: Rc<RefCell<Option<gtk4::Button>>>,
    pub(crate) search_action: gtk4::gio::SimpleAction,
    pub(crate) search_btn: gtk4::Button,
}

pub(crate) fn show_preferences_dialog(ctx: PreferencesContext) {
    let PreferencesContext {
        window: window_pref,
        state: state_pref,
        config: config_pref,
        tx: tx_pref,
        meter: meter_pref,
        model_dropdown: model_pref,
        chat: chat_pref,
        conversations: conversations_pref,
        current_id: current_id_pref,
        details: details_pref,
        indexer: indexer_pref,
        index_row: index_row_pref,
        index_button: index_button_pref,
        search_action: search_action_pref,
        search_btn: search_btn_pref,
    } = ctx;
    let (url, num_ctx) = state_pref
        .lock()
        .map(|state| (state.ollama_url.clone(), state.num_ctx))
        .unwrap_or_else(|_| {
            (
                settings::DEFAULT_OLLAMA_URL.to_string(),
                settings::DEFAULT_NUM_CTX,
            )
        });
    let (default_model, show_generation, show_first_token, show_speed, search_enabled) =
        config_pref
            .lock()
            .map(|config| {
                (
                    config.default_model.clone(),
                    config.show_generation_time,
                    config.show_first_token_time,
                    config.show_generation_speed,
                    config.search_enabled,
                )
            })
            .unwrap_or((None, true, true, true, true));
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
    let search_enable_row = adw::SwitchRow::new();
    search_enable_row.set_title("Enable search");
    search_enable_row.set_subtitle("Index conversations and allow semantic search");
    search_enable_row.set_active(search_enabled);

    let embedding_row = adw::ActionRow::new();
    embedding_row.set_title("Embedding model");
    embedding_row.set_subtitle(search::EMBED_MODEL);
    embedding_row.set_tooltip_text(Some(
        "Used to index conversations. Install it with: ollama pull nomic-embed-text",
    ));
    embedding_row.set_sensitive(search_enabled);

    let rebuild_row = adw::ActionRow::new();
    rebuild_row.set_title("Search index");
    rebuild_row.set_subtitle("Rebuilds every conversation from scratch");
    rebuild_row.set_sensitive(search_enabled);
    let rebuild_btn = gtk4::Button::with_label("Rebuild");
    rebuild_btn.set_valign(gtk4::Align::Center);
    rebuild_btn.add_css_class("flat");
    rebuild_btn.set_sensitive(search_enabled);
    rebuild_row.add_suffix(&rebuild_btn);
    rebuild_row.set_activatable_widget(Some(&rebuild_btn));
    {
        let embedding_row = embedding_row.clone();
        let rebuild_row = rebuild_row.clone();
        let rebuild_btn = rebuild_btn.clone();
        search_enable_row.connect_active_notify(move |row| {
            let active = row.is_active();
            embedding_row.set_sensitive(active);
            rebuild_row.set_sensitive(active);
            rebuild_btn.set_sensitive(active);
        });
    }

    let search_group = adw::PreferencesGroup::new();
    search_group.set_title("Search");
    search_group.set_description(Some(
        "Conversations are indexed in the background so they can be searched by meaning.",
    ));
    search_group.add(&search_enable_row);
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
        let search_enable_row = search_enable_row.clone();
        let search_action = search_action_pref.clone();
        let search_btn = search_btn_pref.clone();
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
            let num_ctx =
                (ctx_row.value() as u32).clamp(settings::MIN_NUM_CTX, settings::MAX_NUM_CTX);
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
            let search_enabled = search_enable_row.is_active();
            let previous_search_enabled = {
                let mut config = config.lock().unwrap();
                let previous = config.search_enabled;
                config.ollama_url = url.clone();
                config.num_ctx = num_ctx;
                config.default_model = default_model.clone();
                config.show_generation_time = show_generation;
                config.show_first_token_time = show_first_token;
                config.show_generation_speed = show_speed;
                config.search_enabled = search_enabled;
                if let Err(error) = settings::save(&config) {
                    eprintln!("settings: could not save: {error}");
                }
                previous
            };
            chat.set_response_display(show_generation, show_first_token, show_speed);
            search_action.set_enabled(search_enabled);
            search_btn.set_sensitive(search_enabled);
            indexer.set_enabled(search_enabled);
            if search_enabled && !previous_search_enabled {
                indexer.reconcile(conversation_ids(&conversations));
            }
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
                model_dropdown.set_model(Some(&gtk4::StringList::new(&["Loading models..."])));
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
}
