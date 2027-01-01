//! Attachment handling: pending files, previews and inlined text attachments.

use crate::renderer;
use crate::store;
use gtk4::gio::prelude::*;
use gtk4::prelude::*;
use gtk4::subclass::prelude::ObjectSubclassIsExt;
use libadwaita as adw;
use libadwaita::prelude::*;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

pub(crate) const MAX_ATTACHMENTS: usize = 12;
const MAX_TEXT_ATTACHMENT: usize = 1024 * 1024;
const MAX_IMAGE_ATTACHMENT: usize = 16 * 1024 * 1024;

#[derive(Clone)]
pub(crate) enum PendingKind {
    Image {
        bytes: Vec<u8>,
        texture: gtk4::gdk::Texture,
        extension: String,
    },
    Text(String),
}

#[derive(Clone)]
pub(crate) struct PendingAttachment {
    pub(crate) id: String,
    pub(crate) display_name: String,
    pub(crate) kind: PendingKind,
}

impl PendingAttachment {
    pub(crate) fn image(
        display_name: String,
        bytes: Vec<u8>,
        texture: gtk4::gdk::Texture,
        extension: String,
    ) -> Self {
        Self {
            id: gtk4::glib::uuid_string_random().to_string(),
            display_name,
            kind: PendingKind::Image {
                bytes,
                texture,
                extension,
            },
        }
    }

    pub(crate) fn text(display_name: String, content: String) -> Self {
        Self {
            id: gtk4::glib::uuid_string_random().to_string(),
            display_name,
            kind: PendingKind::Text(content),
        }
    }
}

/// File picker for images and text files, used by the composer's "+" menu.

mod files;
mod image_preview;
mod load;
mod picker;
mod preview;
mod protocol;
mod tray;

mod zoomable;
#[cfg(test)]
mod tests;

pub(crate) use files::*;
pub(crate) use image_preview::*;
pub(crate) use load::*;
pub(crate) use picker::*;
pub(crate) use preview::*;
pub(crate) use protocol::*;
pub(crate) use tray::*;
