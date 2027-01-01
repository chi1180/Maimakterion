use super::*;
use crate::search;
use crate::settings;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

pub(crate) fn spawn_index_events(
    index_events_rx: async_channel::Receiver<search::IndexEvent>,
    index_prefs_row: Rc<RefCell<Option<adw::ActionRow>>>,
    index_prefs_button: Rc<RefCell<Option<gtk4::Button>>>,
    config: Arc<Mutex<settings::Settings>>,
) {
{
        let row = index_prefs_row.clone();
        let button = index_prefs_button.clone();
        let config = config.clone();
        gtk4::glib::spawn_future_local(async move {
            while let Ok(event) = index_events_rx.recv().await {
                let (subtitle, sensitive) = match event {
                    search::IndexEvent::Progress { done, total } => {
                        (format!("Indexing {done} of {total}…"), false)
                    }
                    search::IndexEvent::Finished { indexed, failed } => {
                        let mut text = format!("{indexed} conversation(s) indexed");
                        if failed > 0 {
                            text.push_str(&format!(", {failed} failed"));
                        }
                        (text, true)
                    }
                    search::IndexEvent::Failed(error) => {
                        eprintln!("search: {error}");
                        (error, true)
                    }
                };
                if let Some(row) = row.borrow().as_ref() {
                    row.set_subtitle(&subtitle);
                }
                if let Some(button) = button.borrow().as_ref() {
                    let enabled = config
                        .lock()
                        .map(|config| config.search_enabled)
                        .unwrap_or(false);
                    button.set_sensitive(sensitive && enabled);
                }
            }
        });
    }
}
