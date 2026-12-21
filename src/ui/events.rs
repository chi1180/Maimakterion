//! Background-to-UI event loop and chat stream event handling.

use crate::app::UiEvent;
use crate::attachments::show_attachment_preview;
use crate::metrics::{
    metrics_first_token_seconds, metrics_generation_seconds, metrics_prompt_speed, metrics_speed,
    nanos_to_secs,
};
use crate::ollama::request_capabilities;
use crate::renderer;
use crate::store;
use crate::ui::chat::{begin_edit, regenerate_last};
use crate::ui::composer::refresh_composer_state;
use crate::ui::context::UiContext;
use crate::ui::details::{refresh_chat_details, set_think_chip};
use crate::ui::models::selected_model;
use crate::ui::sidebar::refresh_sidebar;
use gtk4::prelude::*;

pub(crate) fn spawn_event_loop(ctx: &UiContext, rx: async_channel::Receiver<UiEvent>) {
    let state_rx = ctx.state.clone();
    let model_dropdown_rx = ctx.model_dropdown.clone();
    let context_meter_rx = ctx.meter.clone();
    let chat_rx = ctx.chat.clone();
    let action_btn_rx = ctx.action_btn.clone();
    let cancel_btn_rx = ctx.cancel_btn.clone();
    let text_view_rx = ctx.text_view.clone();
    let add_menu_btn_rx = ctx.add_menu_btn.clone();
    let hint_label_rx = ctx.hint_label.clone();
    let think_action_rx = ctx.think_action.clone();
    let think_chip_rx = ctx.think_chip.clone();
    let config_rx = ctx.config.clone();
    let conversations_rx = ctx.conversations.clone();
    let current_id_rx = ctx.current_id.clone();
    let sidebar_rx = ctx.sidebar.clone();
    let tx_rx = ctx.tx.clone();
    let chat_details_rx = ctx.details.clone();
    let window_rx = ctx.window.clone();
    let indexer_rx = ctx.indexer.clone();
    let edit_ui_rx = ctx.edit_ui.clone();
    let clipboard_rx = gtk4::gdk::Display::default().map(|display| display.clipboard());
    gtk4::glib::spawn_future_local(async move {
        while let Ok(ev) = rx.recv().await {
            match ev {
                UiEvent::ModelsLoaded(models) => {
                    if models.is_empty() {
                        model_dropdown_rx
                            .set_model(Some(&gtk4::StringList::new(&["No models found"])));
                        refresh_composer_state(
                            &state_rx,
                            &current_id_rx,
                            &text_view_rx,
                            &add_menu_btn_rx,
                            &model_dropdown_rx,
                            &cancel_btn_rx,
                            &action_btn_rx,
                            &hint_label_rx,
                        );
                    } else {
                        let refs: Vec<&str> = models.iter().map(|s| s.as_str()).collect();
                        model_dropdown_rx.set_model(Some(&gtk4::StringList::new(&refs)));
                        let default_model = config_rx
                            .lock()
                            .ok()
                            .and_then(|settings| settings.default_model.clone());
                        let selected = default_model
                            .and_then(|name| models.iter().position(|model| model == &name))
                            .unwrap_or(0);
                        model_dropdown_rx.set_selected(selected as u32);
                        refresh_composer_state(
                            &state_rx,
                            &current_id_rx,
                            &text_view_rx,
                            &add_menu_btn_rx,
                            &model_dropdown_rx,
                            &cancel_btn_rx,
                            &action_btn_rx,
                            &hint_label_rx,
                        );
                        // The selection may not change when the list reloads,
                        // so ask for capabilities explicitly as well.
                        if let Some(name) = models.get(selected) {
                            let url = state_rx
                                .lock()
                                .map(|state| state.ollama_url.clone())
                                .unwrap_or_default();
                            request_capabilities(tx_rx.clone(), url, name.clone());
                        }
                    }
                }
                UiEvent::ModelsError(err) => {
                    model_dropdown_rx
                        .set_model(Some(&gtk4::StringList::new(&[&format!("Error: {}", err)])));
                    refresh_composer_state(
                        &state_rx,
                        &current_id_rx,
                        &text_view_rx,
                        &add_menu_btn_rx,
                        &model_dropdown_rx,
                        &cancel_btn_rx,
                        &action_btn_rx,
                        &hint_label_rx,
                    );
                    chat_rx.add_error(&format!("Could not load models: {}", err));
                }
                UiEvent::CapabilitiesLoaded {
                    model,
                    supports_thinking,
                    supports_vision,
                } => {
                    if selected_model(&model_dropdown_rx).as_deref() != Some(model.as_str()) {
                        continue;
                    }
                    let think = {
                        let mut s = state_rx.lock().unwrap();
                        s.supports_thinking = supports_thinking;
                        s.supports_vision = supports_vision;
                        if !supports_thinking {
                            s.think = false;
                        }
                        s.think
                    };
                    if supports_thinking {
                        think_action_rx.set_enabled(true);
                        think_action_rx.set_state(&gtk4::glib::Variant::from(think));
                        set_think_chip(&think_chip_rx, think);
                    } else {
                        think_action_rx.set_enabled(false);
                        think_action_rx.set_state(&gtk4::glib::Variant::from(false));
                        set_think_chip(&think_chip_rx, false);
                    }
                }
                UiEvent::ChatToken { request_id, token } => {
                    // Accumulate for the request's own conversation, ignoring
                    // late tokens from a stopped or superseded request. Only
                    // the conversation currently on screen gets the delta.
                    let current = current_id_rx.lock().unwrap().clone();
                    let viewing = {
                        let mut s = match state_rx.lock() {
                            Ok(state) => state,
                            Err(_) => continue,
                        };
                        if s.active_request != request_id {
                            continue;
                        }
                        if s.current_assistant.is_empty() {
                            s.current_thinking.clear();
                        }
                        s.current_assistant.push_str(&token);
                        s.generating_id.is_some()
                            && s.generating_id.as_deref() == current.as_deref()
                    };
                    if viewing {
                        chat_rx.append_delta(&token);
                    }
                }
                UiEvent::ThinkingToken { request_id, token } => {
                    let current = current_id_rx.lock().unwrap().clone();
                    let viewing = {
                        let mut s = match state_rx.lock() {
                            Ok(state) => state,
                            Err(_) => continue,
                        };
                        if s.active_request != request_id {
                            continue;
                        }
                        s.current_thinking.push_str(&token);
                        s.generating_id.is_some()
                            && s.generating_id.as_deref() == current.as_deref()
                    };
                    if viewing {
                        chat_rx.append_thinking(&token);
                    }
                }
                UiEvent::ChatDone {
                    request_id,
                    metrics,
                } => {
                    let current = current_id_rx.lock().unwrap().clone();
                    let (
                        target_id,
                        assistant_text,
                        stored_metrics,
                        changed,
                        viewing,
                        assistant_index,
                        prompt_eval_count,
                        eval_count,
                        limit,
                    ) = {
                        let mut s = state_rx.lock().unwrap();
                        if s.active_request != request_id {
                            continue;
                        }
                        let target_id = s.generating_id.clone();
                        let viewing =
                            target_id.is_some() && target_id.as_deref() == current.as_deref();
                        let assistant_text = s.current_assistant.clone();
                        let changed = !assistant_text.is_empty();
                        let stored_metrics = store::StoredMetrics::from(&metrics);
                        if changed && viewing {
                            s.messages.push(
                                store::StoredMessage::new(
                                    "assistant",
                                    assistant_text.clone(),
                                    Vec::new(),
                                )
                                .with_metrics(stored_metrics.clone()),
                            );
                        }
                        let assistant_index =
                            (changed && viewing).then(|| s.messages.len().saturating_sub(1));
                        s.current_assistant.clear();
                        s.current_thinking.clear();
                        s.is_generating = false;
                        s.generating_id = None;
                        (
                            target_id,
                            assistant_text,
                            stored_metrics,
                            changed,
                            viewing,
                            assistant_index,
                            metrics.prompt_eval_count,
                            metrics.eval_count,
                            s.num_ctx,
                        )
                    };
                    if changed {
                        let mut items = conversations_rx.lock().unwrap();
                        if let Some(id) = target_id.as_deref() {
                            if let Some(conversation) =
                                items.iter_mut().find(|conversation| conversation.id == id)
                            {
                                conversation.push_message(
                                    store::StoredMessage::new(
                                        "assistant",
                                        assistant_text,
                                        Vec::new(),
                                    )
                                    .with_metrics(stored_metrics),
                                );
                                conversation.unread = !viewing;
                                let _ = store::save(conversation);
                                indexer_rx.index(conversation.clone());
                            }
                        }
                    }
                    let footer_metrics = metrics.clone();
                    refresh_composer_state(
                        &state_rx,
                        &current_id_rx,
                        &text_view_rx,
                        &add_menu_btn_rx,
                        &model_dropdown_rx,
                        &cancel_btn_rx,
                        &action_btn_rx,
                        &hint_label_rx,
                    );
                    if changed {
                        refresh_sidebar(&sidebar_rx, &conversations_rx, &current_id_rx);
                    }
                    if viewing {
                        context_meter_rx.update(limit, prompt_eval_count, eval_count);
                        chat_rx.finish_assistant();
                        if let Some(index) = assistant_index {
                            chat_rx.set_response_metrics(
                                index,
                                &renderer::ResponseFooterMetrics {
                                    input: footer_metrics.input_tokens(),
                                    output: footer_metrics.output_tokens(),
                                    total: footer_metrics.total_tokens(),
                                    generation: metrics_generation_seconds(&footer_metrics),
                                    first_token: metrics_first_token_seconds(&footer_metrics),
                                    speed: metrics_speed(&footer_metrics),
                                    prompt_speed: metrics_prompt_speed(&footer_metrics),
                                    load: footer_metrics.load_duration.map(nanos_to_secs),
                                },
                            );
                        }
                        refresh_chat_details(
                            &chat_details_rx,
                            &state_rx,
                            &conversations_rx,
                            &current_id_rx,
                            &model_dropdown_rx,
                            &chat_rx,
                        );
                    }
                }
                ev @ (UiEvent::ChatError { .. } | UiEvent::ChatStopped { .. }) => {
                    let (request_id, err) = match &ev {
                        UiEvent::ChatError {
                            request_id,
                            message,
                        } => (*request_id, Some(message.clone())),
                        UiEvent::ChatStopped { request_id } => (*request_id, None),
                        _ => unreachable!(),
                    };
                    let current = current_id_rx.lock().unwrap().clone();
                    let (target_id, partial, changed, viewing) = {
                        let mut s = state_rx.lock().unwrap();
                        if s.active_request != request_id {
                            continue;
                        }
                        let target_id = s.generating_id.clone();
                        let viewing =
                            target_id.is_some() && target_id.as_deref() == current.as_deref();
                        // Keep the partial answer visible and in history so the
                        // next turn stays consistent with what the user saw.
                        // ChatStopped shares this cleanup but is not an error.
                        let partial = s.current_assistant.clone();
                        let changed = !partial.is_empty();
                        if changed && viewing {
                            s.messages.push(store::StoredMessage::new(
                                "assistant",
                                partial.clone(),
                                Vec::new(),
                            ));
                        }
                        s.current_assistant.clear();
                        s.current_thinking.clear();
                        s.is_generating = false;
                        s.generating_id = None;
                        (target_id, partial, changed, viewing)
                    };
                    if changed {
                        let mut items = conversations_rx.lock().unwrap();
                        if let Some(id) = target_id.as_deref() {
                            if let Some(conversation) =
                                items.iter_mut().find(|conversation| conversation.id == id)
                            {
                                conversation.push("assistant", partial);
                                conversation.unread = !viewing;
                                let _ = store::save(conversation);
                                indexer_rx.index(conversation.clone());
                            }
                        }
                    }
                    refresh_composer_state(
                        &state_rx,
                        &current_id_rx,
                        &text_view_rx,
                        &add_menu_btn_rx,
                        &model_dropdown_rx,
                        &cancel_btn_rx,
                        &action_btn_rx,
                        &hint_label_rx,
                    );
                    if changed {
                        refresh_sidebar(&sidebar_rx, &conversations_rx, &current_id_rx);
                    }
                    if viewing {
                        chat_rx.finish_assistant();
                        if let Some(err) = err {
                            chat_rx.add_error(&err);
                        }
                        refresh_chat_details(
                            &chat_details_rx,
                            &state_rx,
                            &conversations_rx,
                            &current_id_rx,
                            &model_dropdown_rx,
                            &chat_rx,
                        );
                    }
                }
                UiEvent::Renderer(event) => match event {
                    renderer::RendererEvent::Copy(text) => {
                        if let Some(clipboard) = &clipboard_rx {
                            clipboard.set_text(&text);
                        }
                    }
                    renderer::RendererEvent::Redo => {
                        regenerate_last(
                            &state_rx,
                            &tx_rx,
                            &chat_rx,
                            &model_dropdown_rx,
                            &action_btn_rx,
                            &conversations_rx,
                            &current_id_rx,
                            &sidebar_rx,
                            &context_meter_rx,
                            &chat_details_rx,
                            &indexer_rx,
                        );
                    }
                    renderer::RendererEvent::PreviewAttachment {
                        index,
                        kind,
                        position,
                    } => {
                        show_attachment_preview(
                            &window_rx,
                            &conversations_rx,
                            &current_id_rx,
                            index,
                            kind,
                            position,
                        );
                    }
                    renderer::RendererEvent::EditPrompt { index, .. } => {
                        begin_edit(&edit_ui_rx, index);
                    }
                },
            }
        }
    });
}
