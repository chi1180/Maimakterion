use super::*;

pub(crate) fn install(ctx: &UiContext, search_btn: &gtk4::Button, app: &adw::Application) {
    let config = ctx.config.clone();
    let window = ctx.window.clone();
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
}
