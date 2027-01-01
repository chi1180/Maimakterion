use super::*;

pub(crate) fn row_position(list: &gtk4::ListBox, row: &gtk4::ListBoxRow) -> Option<usize> {
    let target = row.clone().upcast::<gtk4::Widget>();
    let mut index = 0usize;
    let mut child = list.first_child();
    while let Some(current) = child {
        if current == target {
            return Some(index);
        }
        if !current.has_css_class("sidebar-section-row") {
            index += 1;
        }
        child = current.next_sibling();
    }
    None
}

/// Snapshot of the conversation ids for a reconcile or rebuild pass. Only ids
/// cross the thread boundary; the indexer reads each body from disk as it
/// reaches it, so the whole corpus is never copied at once.
pub(crate) fn conversation_ids(
    conversations: &Arc<Mutex<Vec<store::Conversation>>>,
) -> Vec<String> {
    conversations
        .lock()
        .unwrap()
        .iter()
        .map(|conversation| conversation.id.clone())
        .collect()
}

/// Select the sidebar row for one conversation. Rows are rendered in the same
/// sorted order as the conversations vector, so the sorted position of the id
/// is the position of its row.
pub(crate) fn select_sidebar_row(
    list: &gtk4::ListBox,
    conversations: &Arc<Mutex<Vec<store::Conversation>>>,
    id: &str,
) {
    let index = {
        let mut items = conversations.lock().unwrap();
        store::Conversation::sort(&mut items);
        match items.iter().position(|conversation| conversation.id == id) {
            Some(index) => index,
            None => return,
        }
    };
    let mut position = 0usize;
    let mut child = list.first_child();
    while let Some(current) = child {
        if !current.has_css_class("sidebar-section-row") {
            if position == index {
                if let Ok(row) = current.downcast::<gtk4::ListBoxRow>() {
                    list.select_row(Some(&row));
                }
                return;
            }
            position += 1;
        }
        child = current.next_sibling();
    }
}

/// Build a menu item that activates a string-parameterized window action with
/// the conversation id as its target.
pub(crate) fn sidebar_menu_item(label: &str, action: &str, id: &str) -> gtk4::gio::MenuItem {
    let item = gtk4::gio::MenuItem::new(Some(label), Some(action));
    item.set_attribute_value("target", Some(&gtk4::glib::Variant::from(id)));
    item
}
