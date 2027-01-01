use super::*;
use crate::app::UiEvent;
use crate::renderer;
use crate::settings;
use libadwaita as adw;
use std::sync::{Arc, Mutex};

pub(crate) fn build(
    content_box: &gtk4::Box,
    tx: &async_channel::Sender<UiEvent>,
    config: &Arc<Mutex<settings::Settings>>,
) -> renderer::ChatRenderer {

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
        chat.append_delta(include_str!("../../../renderer/demo.md"));
        chat.finish_assistant();
    }

    chat
}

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
