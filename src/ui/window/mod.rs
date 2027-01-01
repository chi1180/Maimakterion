//! Main application window construction and action wiring.

use crate::app::{AppState, UiEvent};
use crate::attachments::{PendingAttachment, refresh_attachment_tray};
use crate::ollama::request_models;
use crate::ui::chat::{ChatView, EditUi, cancel_edit, cancel_edit_for};
use crate::ui::context::UiContext;
use crate::ui::details::{refresh_chat_details, set_think_chip};
use crate::ui::dialogs::{
    DownloadFormat, PreferencesContext, delete_conversation_ui, download_conversation,
    rename_conversation_ui, show_preferences_dialog, show_search_dialog,
};
use crate::ui::sidebar::{conversation_ids, refresh_sidebar, row_position};
use crate::{search, settings, store};

use gtk4::gio::prelude::*;
use gtk4::prelude::*;
use libadwaita as adw;
use libadwaita::prelude::*;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

mod actions;
mod app_actions;
mod chat_area;
mod composer;
mod edge_peek;
mod shell;
mod sidebar_actions;
mod startup;
mod test_harness;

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
    let index_prefs_row: Rc<RefCell<Option<adw::ActionRow>>> = Rc::new(RefCell::new(None));
    let index_prefs_button: Rc<RefCell<Option<gtk4::Button>>> = Rc::new(RefCell::new(None));

    startup::spawn_index_events(
        index_events_rx,
        index_prefs_row.clone(),
        index_prefs_button.clone(),
        config.clone(),
    );

    let shell::Shell {
        window,
        new_chat_btn,
        search_btn,
        sidebar_toggle,
        sidebar_box,
        sidebar_list,
        split,
        toolbar_view,
        chat_details,
    } = shell::build(app, &conversations, &current_id);

    let content_box = gtk4::Box::new(gtk4::Orientation::Vertical, 0);

    let chat = chat_area::build(&content_box, &tx, &config);

    let composer::Composer {
        pending,
        attachment_tray,
        attachment_scroller,
        input_outer,
        text_view,
        add_menu_btn,
        model_dropdown,
        action_btn,
        cancel_btn,
        context_meter,
        think_chip,
        think_action,
        hint_label,
    } = composer::build();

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


    actions::install(&ctx, &new_chat_btn);
    sidebar_actions::install(&ctx);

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

    edge_peek::install(&window, &sidebar_box, &sidebar_toggle);

    // Initial model fetch
    request_models(tx.clone(), state.lock().unwrap().ollama_url.clone());

    // Bring the search index up to date with whatever changed while the app
    // was closed. Only messages that differ are re-embedded.
    indexer.reconcile(conversation_ids(&conversations));

    crate::ui::events::spawn_event_loop(&ctx, rx);

    crate::ui::composer::connect_send_button(&ctx);

    app_actions::install(&ctx, &search_btn, app);

    test_harness::maybe_install(&ctx);

    window.present();
}
