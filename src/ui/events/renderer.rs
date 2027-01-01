use super::*;
use crate::attachments::show_attachment_preview;
use crate::renderer;
use crate::ui::chat::{begin_edit, regenerate_last};

pub(crate) fn handle(
    ctx: &UiContext,
    clipboard: &Option<gtk4::gdk::Clipboard>,
    event: renderer::RendererEvent,
) {
    match event {
        renderer::RendererEvent::Copy(text) => {
            if let Some(clipboard) = clipboard {
                clipboard.set_text(&text);
            }
        }
        renderer::RendererEvent::Redo => {
            regenerate_last(
                &ctx.state,
                &ctx.tx,
                &ctx.chat,
                &ctx.model_dropdown,
                &ctx.action_btn,
                &ctx.conversations,
                &ctx.current_id,
                &ctx.sidebar,
                &ctx.meter,
                &ctx.details,
                &ctx.indexer,
            );
        }
        renderer::RendererEvent::PreviewAttachment {
            index,
            kind,
            position,
        } => {
            show_attachment_preview(
                &ctx.window,
                &ctx.conversations,
                &ctx.current_id,
                index,
                kind,
                position,
            );
        }
        renderer::RendererEvent::EditPrompt { index } => {
            begin_edit(&ctx.edit_ui, index);
        }
    }
}
