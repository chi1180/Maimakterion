use super::*;

pub(crate) fn wire_think_action(ctx: &UiContext) {
    {
        let state = ctx.state.clone();
        let chip = ctx.think_chip.clone();
        ctx.think_action.connect_change_state(move |action, value| {
            let active = value.and_then(|value| value.get::<bool>()).unwrap_or(false);
            action.set_state(&gtk4::glib::Variant::from(active));
            if let Ok(mut state) = state.lock() {
                state.think = active;
            }
            set_think_chip(&chip, active);
        });
    }
    ctx.window.add_action(&ctx.think_action);
    // Stay disabled until the selected model reports its capabilities.
    ctx.think_action.set_enabled(false);
    {
        let action = ctx.think_action.clone();
        ctx.think_chip.connect_clicked(move |_| {
            action.change_state(&gtk4::glib::Variant::from(false));
        });
    }
}

pub(crate) fn wire_model_capabilities(ctx: &UiContext) {
    // Ask Ollama which capabilities the selected model has whenever the
    // selection changes; the thinking action follows the answer.
    {
        let tx_caps = ctx.tx.clone();
        let state_caps = ctx.state.clone();
        let think_action_caps = ctx.think_action.clone();
        let think_chip_caps = ctx.think_chip.clone();
        ctx.model_dropdown.connect_selected_notify(move |dropdown| {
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
}
