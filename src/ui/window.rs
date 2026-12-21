//! Main application window construction and action wiring.

use crate::app::{AppState, UiEvent};
use crate::attachments::{PendingAttachment, refresh_attachment_tray};
use crate::ollama::request_models;
use crate::ui::chat::{ChatView, EditUi, cancel_edit, cancel_edit_for, replay_history};
use crate::ui::context::UiContext;
use crate::ui::details::{ChatDetails, ContextMeter, refresh_chat_details, set_think_chip};
use crate::ui::dialogs::{
    DownloadFormat, PreferencesContext, delete_conversation_ui, download_conversation,
    rename_conversation_ui, show_preferences_dialog, show_search_dialog,
};
use crate::ui::sidebar::{PINNED_EXPANDED, conversation_ids, refresh_sidebar, row_position};
use crate::{renderer, search, settings, store};

use gtk4::gio::prelude::*;
use gtk4::prelude::*;
use libadwaita as adw;
use libadwaita::prelude::*;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::{Arc, Mutex};

pub(crate) fn build_ui(app: &adw::Application) {
    crate::ui::style::install();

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
        config.lock().unwrap().search_enabled,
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
        let config = config.clone();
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
                    let enabled = config
                        .lock()
                        .map(|config| config.search_enabled)
                        .unwrap_or(false);
                    button.set_sensitive(sensitive && enabled);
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
        chat.append_delta(include_str!("../../renderer/demo.md"));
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

    let composer = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
    composer.add_css_class("composer");

    // Top layer: the message field spans the full width of the input box.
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
    entry_scrolled.set_margin_top(2);
    entry_scrolled.set_margin_start(2);
    entry_scrolled.set_margin_end(2);
    entry_scrolled.set_child(Some(&text_view));
    composer.append(&entry_scrolled);

    // Bottom layer: add button on the left, tools grouped on the right.
    let composer_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
    composer_row.set_margin_bottom(2);
    composer_row.set_margin_start(2);
    composer_row.set_margin_end(2);

    // Left edge: one menu for files and thinking mode.
    let add_menu_btn = gtk4::MenuButton::new();
    add_menu_btn.set_icon_name("list-add-symbolic");
    add_menu_btn.set_tooltip_text(Some("Add a file or toggle thinking"));
    add_menu_btn.add_css_class("flat");
    add_menu_btn.add_css_class("round-button");
    add_menu_btn.set_valign(gtk4::Align::Center);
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

    let composer_spacer = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
    composer_spacer.set_hexpand(true);
    composer_row.append(&composer_spacer);

    // Right group: model and send/stop.
    let model_dropdown = gtk4::DropDown::from_strings(&["Loading models..."]);
    model_dropdown.add_css_class("model-pill");
    model_dropdown.set_tooltip_text(Some("Select model"));
    model_dropdown.set_sensitive(false);
    model_dropdown.set_valign(gtk4::Align::Center);
    composer_row.append(&model_dropdown);

    let action_btn = gtk4::Button::from_icon_name("mail-send-symbolic");
    action_btn.set_tooltip_text(Some("Send message"));
    action_btn.add_css_class("suggested-action");
    action_btn.add_css_class("pill-button");
    action_btn.set_valign(gtk4::Align::Center);

    // Shown only while the latest prompt is being edited. It drops the
    // composer changes and restores the held user message and answer.
    let cancel_btn = gtk4::Button::with_label("Cancel");
    cancel_btn.set_tooltip_text(Some("Cancel editing and restore the last exchange"));
    cancel_btn.add_css_class("flat");
    cancel_btn.set_valign(gtk4::Align::Center);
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

    // Thinking is a stateful action shared by the "+" menu and the status chip.
    let think_action =
        gtk4::gio::SimpleAction::new_stateful("thinking", None, &gtk4::glib::Variant::from(true));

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
        text_view: text_view.clone(),
        add_menu_btn: add_menu_btn.clone(),
        cancel_btn: cancel_btn.clone(),
        action_btn: action_btn.clone(),
        hint_label: hint_label.clone(),
        edit_ui: edit_ui.clone(),
    };

    let ctx = UiContext {
        window: window.clone(),
        config: config.clone(),
        state: state.clone(),
        conversations: conversations.clone(),
        current_id: current_id.clone(),
        tx: tx.clone(),
        indexer: indexer.clone(),
        chat: chat.clone(),
        sidebar: sidebar_list.clone(),
        model_dropdown: model_dropdown.clone(),
        think_action: think_action.clone(),
        think_chip: think_chip.clone(),
        meter: context_meter.clone(),
        pending: pending.clone(),
        attachment_tray: attachment_tray.clone(),
        attachment_scroller: attachment_scroller.clone(),
        details: chat_details.clone(),
        text_view: text_view.clone(),
        add_menu_btn: add_menu_btn.clone(),
        hint_label: hint_label.clone(),
        action_btn: action_btn.clone(),
        cancel_btn: cancel_btn.clone(),
        edit_ui: edit_ui.clone(),
        view: view.clone(),
        index_prefs_row: index_prefs_row.clone(),
        index_prefs_button: index_prefs_button.clone(),
    };

    crate::ui::composer::connect_cancel_button(&ctx);

    crate::ui::composer::install_key_controller(&ctx);

    crate::ui::composer::connect_orb_state(&ctx);

    crate::ui::composer::register_add_file_action(&ctx);

    crate::ui::composer::install_drop_targets(&ctx);

    crate::ui::composer::wire_think_action(&ctx);

    crate::ui::details::wire_details_buttons(&ctx);

    crate::ui::composer::wire_model_capabilities(&ctx);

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
            state.current_thinking.clear();
            state.generating_id = None;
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

    crate::ui::events::spawn_event_loop(&ctx, rx);

    crate::ui::composer::connect_send_button(&ctx);

    // Semantic search over every conversation. The dialog is opened from the
    // header button, the hamburger menu and Ctrl+Shift+F when Search is
    // enabled in Preferences.
    let search_action = gtk4::gio::SimpleAction::new("search", None);
    {
        let window = ctx.window.clone();
        let view = ctx.view.clone();
        let indexer = ctx.indexer.clone();
        let config = config.clone();
        search_action.connect_activate(move |_, _| {
            let enabled = config
                .lock()
                .map(|config| config.search_enabled)
                .unwrap_or(false);
            if enabled {
                show_search_dialog(&window, &view, &indexer);
            }
        });
    }
    window.add_action(&search_action);
    {
        let action = search_action.clone();
        search_btn.connect_clicked(move |_| action.activate(None));
    }
    let search_enabled = config.lock().unwrap().search_enabled;
    search_action.set_enabled(search_enabled);
    search_btn.set_sensitive(search_enabled);

    let preferences_action = gtk4::gio::SimpleAction::new("preferences", None);
    {
        let prefs = PreferencesContext {
            window: ctx.window.clone(),
            state: ctx.state.clone(),
            config: ctx.config.clone(),
            tx: ctx.tx.clone(),
            meter: ctx.meter.clone(),
            model_dropdown: ctx.model_dropdown.clone(),
            chat: ctx.chat.clone(),
            conversations: ctx.conversations.clone(),
            current_id: ctx.current_id.clone(),
            details: ctx.details.clone(),
            indexer: ctx.indexer.clone(),
            index_row: ctx.index_prefs_row.clone(),
            index_button: ctx.index_prefs_button.clone(),
            search_action: search_action.clone(),
            search_btn: search_btn.clone(),
        };
        preferences_action.connect_activate(move |_, _| {
            show_preferences_dialog(prefs.clone());
        });
    }
    window.add_action(&preferences_action);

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
