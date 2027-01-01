use crate::ollama::request_capabilities;
use crate::ui::composer::refresh_composer_state;
use crate::ui::context::UiContext;
use crate::ui::details::set_think_chip;
use crate::ui::models::selected_model;

pub(crate) fn loaded(ctx: &UiContext, models: Vec<String>) {
                    if models.is_empty() {
                        ctx.model_dropdown
                            .set_model(Some(&gtk4::StringList::new(&["No models found"])));
                        refresh_composer_state(
                            &ctx.state,
                            &ctx.current_id,
                            &ctx.text_view,
                            &ctx.add_menu_btn,
                            &ctx.model_dropdown,
                            &ctx.cancel_btn,
                            &ctx.action_btn,
                            &ctx.hint_label,
                        );
                    } else {
                        let refs: Vec<&str> = models.iter().map(|s| s.as_str()).collect();
                        ctx.model_dropdown.set_model(Some(&gtk4::StringList::new(&refs)));
                        let default_model = ctx.config
                            .lock()
                            .ok()
                            .and_then(|settings| settings.default_model.clone());
                        let selected = default_model
                            .and_then(|name| models.iter().position(|model| model == &name))
                            .unwrap_or(0);
                        ctx.model_dropdown.set_selected(selected as u32);
                        refresh_composer_state(
                            &ctx.state,
                            &ctx.current_id,
                            &ctx.text_view,
                            &ctx.add_menu_btn,
                            &ctx.model_dropdown,
                            &ctx.cancel_btn,
                            &ctx.action_btn,
                            &ctx.hint_label,
                        );
                        // The selection may not change when the list reloads,
                        // so ask for capabilities explicitly as well.
                        if let Some(name) = models.get(selected) {
                            let url = ctx.state
                                .lock()
                                .map(|state| state.ollama_url.clone())
                                .unwrap_or_default();
                            request_capabilities(ctx.tx.clone(), url, name.clone());
                        }
                    }
}

pub(crate) fn error(ctx: &UiContext, err: String) {
                    ctx.model_dropdown
                        .set_model(Some(&gtk4::StringList::new(&[&format!("Error: {}", err)])));
                    refresh_composer_state(
                        &ctx.state,
                        &ctx.current_id,
                        &ctx.text_view,
                        &ctx.add_menu_btn,
                        &ctx.model_dropdown,
                        &ctx.cancel_btn,
                        &ctx.action_btn,
                        &ctx.hint_label,
                    );
                    ctx.chat.add_error(&format!("Could not load models: {}", err));
}

pub(crate) fn capabilities(
    ctx: &UiContext,
    model: String,
    supports_thinking: bool,
    supports_vision: bool,
) {
                    if selected_model(&ctx.model_dropdown).as_deref() != Some(model.as_str()) {
                        return;
                    }
                    let think = {
                        let mut s = ctx.state.lock().unwrap();
                        s.supports_thinking = supports_thinking;
                        s.supports_vision = supports_vision;
                        if !supports_thinking {
                            s.think = false;
                        }
                        s.think
                    };
                    if supports_thinking {
                        ctx.think_action.set_enabled(true);
                        ctx.think_action.set_state(&gtk4::glib::Variant::from(think));
                        set_think_chip(&ctx.think_chip, think);
                    } else {
                        ctx.think_action.set_enabled(false);
                        ctx.think_action.set_state(&gtk4::glib::Variant::from(false));
                        set_think_chip(&ctx.think_chip, false);
                    }
}
