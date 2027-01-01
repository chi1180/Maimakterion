//! Modal dialogs: semantic search, rename/delete confirmation and export.

use crate::app::AppState;
use crate::attachments::{PendingAttachment, refresh_attachment_tray};
use crate::formatting::export_name;
use crate::ollama::request_models;
use crate::renderer;
use crate::search;
use crate::settings;
use crate::store;
use crate::ui::chat::ChatView;
use crate::ui::details::{ChatDetails, ContextMeter, refresh_chat_details};
use crate::ui::models::{model_names, select_model};
use crate::ui::sidebar::conversation_ids;
use crate::ui::sidebar::refresh_sidebar;
use gtk4::prelude::*;
use libadwaita as adw;
use libadwaita::prelude::*;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::{Arc, Mutex};

mod download;
mod pref_present;
mod preferences;
mod remove;
mod rename;
#[path = "search.rs"]
mod search_dialog;
mod search_rows;
mod search_session;

pub(crate) use download::*;
pub(crate) use pref_present::*;
pub(crate) use preferences::*;
pub(crate) use remove::*;
pub(crate) use rename::*;
pub(crate) use search_dialog::*;
pub(crate) use search_rows::*;
pub(crate) use search_session::*;
