use super::*;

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

pub(crate) struct PreferencesControls {
    pub(crate) url_row: adw::EntryRow,
    pub(crate) ctx_row: adw::SpinRow,
    pub(crate) model_row: adw::ComboRow,
    pub(crate) generation_time_row: adw::SwitchRow,
    pub(crate) first_token_row: adw::SwitchRow,
    pub(crate) speed_row: adw::SwitchRow,
    pub(crate) search_enable_row: adw::SwitchRow,
    pub(crate) rebuild_row: adw::ActionRow,
    pub(crate) rebuild_btn: gtk4::Button,
    pub(crate) page: adw::PreferencesPage,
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

    let controls = PreferencesControls {
        url_row,
        ctx_row,
        model_row,
        generation_time_row,
        first_token_row,
        speed_row,
        search_enable_row,
        rebuild_row,
        rebuild_btn,
        page,
    };
    let ctx = PreferencesContext {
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
    };
    present_dialog(ctx, controls);
}
