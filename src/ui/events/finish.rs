use crate::app::UiEvent;
use crate::metrics::{
    metrics_first_token_seconds, metrics_generation_seconds, metrics_prompt_speed, metrics_speed,
    nanos_to_secs,
};
use crate::renderer;
use crate::store;
use crate::ui::composer::refresh_composer_state;
use crate::ui::context::UiContext;
use crate::ui::details::refresh_chat_details;
use crate::ui::sidebar::refresh_sidebar;

pub(crate) fn done(
    ctx: &UiContext,
    request_id: u64,
    metrics: crate::metrics::ResponseMetrics,
) {
                    let current = ctx.current_id.lock().unwrap().clone();
                    let (
                        target_id,
                        assistant_text,
                        stored_metrics,
                        changed,
                        viewing,
                        assistant_index,
                    ) = {
                        let mut s = ctx.state.lock().unwrap();
                        if s.active_request != request_id {
                            return;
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
                        )
                    };
                    if changed {
                        let mut items = ctx.conversations.lock().unwrap();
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
                                ctx.indexer.index(conversation.clone());
                            }
                        }
                    }
                    let footer_metrics = metrics.clone();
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
                    if changed {
                        refresh_sidebar(&ctx.sidebar, &ctx.conversations, &ctx.current_id);
                    }
                    if viewing {
                        ctx.chat.finish_assistant();
                        if let Some(index) = assistant_index {
                            ctx.chat.set_response_metrics(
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
                            &ctx.details,
                            &ctx.meter,
                            &ctx.state,
                            &ctx.conversations,
                            &ctx.current_id,
                            &ctx.model_dropdown,
                            &ctx.chat,
                        );
                    }
}

pub(crate) fn failed(ctx: &UiContext, ev: UiEvent) {
                    let (request_id, err) = match &ev {
                        UiEvent::ChatError {
                            request_id,
                            message,
                        } => (*request_id, Some(message.clone())),
                        UiEvent::ChatStopped { request_id } => (*request_id, None),
                        _ => unreachable!(),
                    };
                    let current = ctx.current_id.lock().unwrap().clone();
                    let (target_id, partial, changed, viewing) = {
                        let mut s = ctx.state.lock().unwrap();
                        if s.active_request != request_id {
                            return;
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
                        let mut items = ctx.conversations.lock().unwrap();
                        if let Some(id) = target_id.as_deref() {
                            if let Some(conversation) =
                                items.iter_mut().find(|conversation| conversation.id == id)
                            {
                                conversation.push("assistant", partial);
                                conversation.unread = !viewing;
                                let _ = store::save(conversation);
                                ctx.indexer.index(conversation.clone());
                            }
                        }
                    }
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
                    if changed {
                        refresh_sidebar(&ctx.sidebar, &ctx.conversations, &ctx.current_id);
                    }
                    if viewing {
                        ctx.chat.finish_assistant();
                        if let Some(err) = err {
                            ctx.chat.add_error(&err);
                        }
                        refresh_chat_details(
                            &ctx.details,
                            &ctx.meter,
                            &ctx.state,
                            &ctx.conversations,
                            &ctx.current_id,
                            &ctx.model_dropdown,
                            &ctx.chat,
                        );
                    }
}
