use super::*;
use crate::ui::chat::replay_history;

pub(crate) fn maybe_install(ctx: &UiContext) {
    let window = ctx.window.clone();
    let action_btn = ctx.action_btn.clone();
    let text_view = ctx.text_view.clone();
    let state = ctx.state.clone();
    let conversations = ctx.conversations.clone();
    let current_id = ctx.current_id.clone();
    let sidebar_list = ctx.sidebar.clone();
    let chat = ctx.chat.clone();
    if std::env::var_os("MAIMAKTERION_TEST").is_some() {
        let mode = std::env::var("MAIMAKTERION_TEST").unwrap_or_default();
        let window_t = window.clone();
        let action = action_btn.clone();
        let text = text_view.clone();
        let state_t = state.clone();
        let conversations_t = conversations.clone();
        let current_t = current_id.clone();
        let sidebar_t = sidebar_list.clone();
        let chat_t = chat.clone();
        eprintln!("TEST: mode {mode}");
        gtk4::glib::timeout_add_seconds_local(2, move || {
            match mode.as_str() {
                "seed" => {
                    eprintln!("TEST: seeding conversation");
                    let mut conversation = store::Conversation::new(Some("qwen4:latest".into()));
                    conversation.set_title_from("hi");
                    conversation.push("user", "hi".to_string());
                    conversation.push("assistant", "good noon !".to_string());
                    let _ = store::save(&conversation);
                    eprintln!("TEST: saved");
                    let id = conversation.id.clone();
                    let history = conversation.messages.clone();
                    conversations_t.lock().unwrap().push(conversation);
                    eprintln!("TEST: pushed");
                    state_t.lock().unwrap().messages = history.clone();
                    eprintln!("TEST: state messages");
                    *current_t.lock().unwrap() = Some(id.clone());
                    eprintln!("TEST: current id");
                    refresh_sidebar(&sidebar_t, &conversations_t, &current_t);
                    eprintln!("TEST: sidebar refreshed");
                    replay_history(&chat_t, &id, &history);
                    eprintln!("TEST: history replayed");
                    let window2 = window_t.clone();
                    gtk4::glib::timeout_add_seconds_local(1, move || {
                        eprintln!("TEST: seeded, emitting attach");
                        let _ =
                            gtk4::prelude::WidgetExt::activate_action(&window2, "add-file", None);
                        gtk4::glib::ControlFlow::Break
                    });
                }
                "attach" => {
                    eprintln!("TEST: emitting attach");
                    let _ = gtk4::prelude::WidgetExt::activate_action(&window_t, "add-file", None);
                }
                "send-then-attach" => {
                    eprintln!("TEST: sending message");
                    text.buffer().set_text("Say hi in one word.");
                    action.emit_clicked();
                    let window2 = window_t.clone();
                    let state2 = state_t.clone();
                    gtk4::glib::timeout_add_local(
                        std::time::Duration::from_millis(500),
                        move || {
                            let generating = state2
                                .lock()
                                .map(|state| state.is_generating)
                                .unwrap_or(false);
                            if generating {
                                return gtk4::glib::ControlFlow::Continue;
                            }
                            eprintln!("TEST: generating done, emitting attach");
                            let _ = gtk4::prelude::WidgetExt::activate_action(
                                &window2, "add-file", None,
                            );
                            gtk4::glib::ControlFlow::Break
                        },
                    );
                }
                _ => {}
            }
            gtk4::glib::ControlFlow::Break
        });
    }

}
