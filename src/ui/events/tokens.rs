use crate::ui::context::UiContext;

pub(crate) fn chat(ctx: &UiContext, request_id: u64, token: String) {
                    // Accumulate for the request's own conversation, ignoring
                    // late tokens from a stopped or superseded request. Only
                    // the conversation currently on screen gets the delta.
                    let current = ctx.current_id.lock().unwrap().clone();
                    let viewing = {
                        let mut s = match ctx.state.lock() {
                            Ok(state) => state,
                            Err(_) => return,
                        };
                        if s.active_request != request_id {
                            return;
                        }
                        if s.current_assistant.is_empty() {
                            s.current_thinking.clear();
                        }
                        s.current_assistant.push_str(&token);
                        s.generating_id.is_some()
                            && s.generating_id.as_deref() == current.as_deref()
                    };
                    if viewing {
                        ctx.chat.append_delta(&token);
                    }
}

pub(crate) fn thinking(ctx: &UiContext, request_id: u64, token: String) {
                    let current = ctx.current_id.lock().unwrap().clone();
                    let viewing = {
                        let mut s = match ctx.state.lock() {
                            Ok(state) => state,
                            Err(_) => return,
                        };
                        if s.active_request != request_id {
                            return;
                        }
                        s.current_thinking.push_str(&token);
                        s.generating_id.is_some()
                            && s.generating_id.as_deref() == current.as_deref()
                    };
                    if viewing {
                        ctx.chat.append_thinking(&token);
                    }
}
