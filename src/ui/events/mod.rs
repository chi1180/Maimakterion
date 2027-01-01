//! Background-to-UI event loop and chat stream event handling.

use crate::app::UiEvent;
use crate::ui::context::UiContext;
use gtk4::prelude::*;

mod finish;
mod models;
mod renderer;
mod tokens;

pub(crate) fn spawn_event_loop(ctx: &UiContext, rx: async_channel::Receiver<UiEvent>) {
    let ctx = ctx.clone();
    let clipboard = gtk4::gdk::Display::default().map(|display| display.clipboard());
    gtk4::glib::spawn_future_local(async move {
        while let Ok(ev) = rx.recv().await {
            match ev {
                UiEvent::ModelsLoaded(models) => models::loaded(&ctx, models),
                UiEvent::ModelsError(err) => models::error(&ctx, err),
                UiEvent::CapabilitiesLoaded {
                    model,
                    supports_thinking,
                    supports_vision,
                } => models::capabilities(&ctx, model, supports_thinking, supports_vision),
                UiEvent::ChatToken { request_id, token } => {
                    tokens::chat(&ctx, request_id, token)
                }
                UiEvent::ThinkingToken { request_id, token } => {
                    tokens::thinking(&ctx, request_id, token)
                }
                UiEvent::ChatDone {
                    request_id,
                    metrics,
                } => finish::done(&ctx, request_id, metrics),
                ev @ (UiEvent::ChatError { .. } | UiEvent::ChatStopped { .. }) => {
                    finish::failed(&ctx, ev)
                }
                UiEvent::Renderer(event) => renderer::handle(&ctx, &clipboard, event),
            }
        }
    });
}
