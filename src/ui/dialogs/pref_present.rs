use super::*;

pub(crate) fn present_dialog(ctx: PreferencesContext, controls: PreferencesControls) {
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
    let PreferencesControls {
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
    } = controls;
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
                &meter,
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
