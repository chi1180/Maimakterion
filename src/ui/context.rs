//! Cloned widget handles and shared state passed to the UI wiring helpers.

use crate::app::{AppState, UiEvent};
use crate::attachments::PendingAttachment;
use crate::renderer;
use crate::search;
use crate::settings;
use crate::store;
use crate::ui::chat::{ChatView, EditUi};
use crate::ui::details::{ChatDetails, ContextMeter};
use libadwaita as adw;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

#[derive(Clone)]
pub(crate) struct UiContext {
    pub(crate) window: adw::ApplicationWindow,
    pub(crate) config: Arc<Mutex<settings::Settings>>,
    pub(crate) state: Arc<Mutex<AppState>>,
    pub(crate) conversations: Arc<Mutex<Vec<store::Conversation>>>,
    pub(crate) current_id: Arc<Mutex<Option<String>>>,
    pub(crate) tx: async_channel::Sender<UiEvent>,
    pub(crate) indexer: search::Indexer,
    pub(crate) chat: renderer::ChatRenderer,
    pub(crate) sidebar: gtk4::ListBox,
    pub(crate) model_dropdown: gtk4::DropDown,
    pub(crate) think_action: gtk4::gio::SimpleAction,
    pub(crate) think_chip: gtk4::Button,
    pub(crate) meter: ContextMeter,
    pub(crate) pending: Arc<Mutex<Vec<PendingAttachment>>>,
    pub(crate) attachment_tray: gtk4::Box,
    pub(crate) attachment_scroller: gtk4::ScrolledWindow,
    pub(crate) details: ChatDetails,
    pub(crate) text_view: gtk4::TextView,
    pub(crate) add_menu_btn: gtk4::MenuButton,
    pub(crate) hint_label: gtk4::Label,
    pub(crate) action_btn: gtk4::Button,
    pub(crate) cancel_btn: gtk4::Button,
    pub(crate) edit_ui: EditUi,
    pub(crate) view: ChatView,
    pub(crate) index_prefs_row: Rc<RefCell<Option<adw::ActionRow>>>,
    pub(crate) index_prefs_button: Rc<RefCell<Option<gtk4::Button>>>,
}
