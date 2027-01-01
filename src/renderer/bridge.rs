use super::*;

pub(crate) fn content_manager(
    on_event: Arc<dyn Fn(RendererEvent) + 'static>,
) -> webkit6::UserContentManager {
        let content_manager = webkit6::UserContentManager::new();
        content_manager.register_script_message_handler(MESSAGE_HANDLER, None);

        let on_event = Arc::new(on_event);
        content_manager.connect_script_message_received(Some(MESSAGE_HANDLER), move |_, value| {
            let raw = value.to_str().to_string();
            let Ok(payload) = serde_json::from_str::<serde_json::Value>(&raw) else {
                return;
            };
            match payload.get("type").and_then(|kind| kind.as_str()) {
                Some("copy") => {
                    if let Some(text) = payload.get("text").and_then(|text| text.as_str()) {
                        (on_event)(RendererEvent::Copy(text.to_string()));
                    }
                }
                Some("action") => {
                    let index = payload
                        .get("index")
                        .and_then(|index| index.as_u64())
                        .unwrap_or(0) as usize;
                    match payload.get("action").and_then(|action| action.as_str()) {
                        Some("redo") => (on_event)(RendererEvent::Redo),
                        Some("edit") => (on_event)(RendererEvent::EditPrompt { index }),
                        Some("preview") => {
                            let position = payload
                                .get("position")
                                .and_then(|position| position.as_u64())
                                .unwrap_or(0) as usize;
                            let kind = match payload.get("kind").and_then(|kind| kind.as_str()) {
                                Some("image") => PreviewKind::Image,
                                _ => PreviewKind::Text,
                            };
                            (on_event)(RendererEvent::PreviewAttachment {
                                index,
                                kind,
                                position,
                            });
                        }
                        _ => {}
                    }
                }
                _ => {}
            }
        });

    content_manager
}
