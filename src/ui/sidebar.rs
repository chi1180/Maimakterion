//! Conversation sidebar rendering and selection helpers.

use crate::store;
use gtk4::prelude::*;
use libadwaita as adw;
use libadwaita::prelude::*;
use std::sync::{Arc, Mutex};

/// Whether the sidebar's pinned section is expanded. It starts collapsed and
/// the choice survives refreshes for as long as the app runs.
pub(crate) static PINNED_EXPANDED: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

pub(crate) struct SidebarEntry {
    pub(crate) id: String,
    pub(crate) title: String,
    pub(crate) pinned: bool,
    pub(crate) unread: bool,
    pub(crate) updated_at: u64,
}

/// Section a conversation falls into based on its last activity, counted in
/// local calendar days so "Today" and "Yesterday" follow the user's timezone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DateBucket {
    Today,
    Yesterday,
    Previous7Days,
    Previous30Days,
    Older,
}

impl DateBucket {
    const ALL: [DateBucket; 5] = [
        DateBucket::Today,
        DateBucket::Yesterday,
        DateBucket::Previous7Days,
        DateBucket::Previous30Days,
        DateBucket::Older,
    ];

    fn label(self) -> &'static str {
        match self {
            DateBucket::Today => "Today",
            DateBucket::Yesterday => "Yesterday",
            DateBucket::Previous7Days => "Previous 7 Days",
            DateBucket::Previous30Days => "Previous 30 Days",
            DateBucket::Older => "Older",
        }
    }
}

fn civil_day_number(year: i64, month: u32, day: u32) -> i64 {
    // Howard Hinnant's days_from_civil: days since 1970-01-01.
    let y = year - if month <= 2 { 1 } else { 0 };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let month = i64::from(month);
    let doy = (153 * (month + if month > 2 { -3 } else { 9 }) + 2) / 5 + i64::from(day) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn local_day_number(millis: u64) -> i64 {
    let seconds = (millis / 1000).min(i64::MAX as u64) as i64;
    match gtk4::glib::DateTime::from_unix_local(seconds) {
        Ok(date_time) => {
            let (year, month, day) = date_time.ymd();
            civil_day_number(i64::from(year), month as u32, day as u32)
        }
        Err(_) => (millis / 86_400_000) as i64,
    }
}

fn now_millis() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(0)
}

fn bucket_for_day(updated_day: i64, today: i64) -> DateBucket {
    match today - updated_day {
        ..=0 => DateBucket::Today,
        1 => DateBucket::Yesterday,
        2..=7 => DateBucket::Previous7Days,
        8..=30 => DateBucket::Previous30Days,
        _ => DateBucket::Older,
    }
}

fn bucket_for(updated_at: u64, today: i64) -> DateBucket {
    bucket_for_day(local_day_number(updated_at), today)
}

/// Position of `row` among the conversation rows of `list`. Unlike
/// `ListBoxRow::index`, this ignores filtering and section headers, so it lines
/// up with the conversations vector that `refresh_sidebar` renders from.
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

/// Rebuild the sidebar from the conversation list. Pinned conversations come
/// first, then the most recent activity. A row's index therefore matches the
/// vector index.
///
/// Rows are built from a snapshot taken under the lock. Widget changes must
/// happen after the lock is released: `gtk_list_box_select_row` and removing a
/// selected row emit `row-selected` synchronously, and that handler locks the
/// same conversations mutex, which would otherwise deadlock the UI thread.
pub(crate) fn refresh_sidebar(
    list: &gtk4::ListBox,
    conversations: &Arc<Mutex<Vec<store::Conversation>>>,
    current_id: &Arc<Mutex<Option<String>>>,
) {
    let (current, entries) = {
        let mut items = conversations.lock().unwrap();
        store::Conversation::sort(&mut items);
        let entries: Vec<SidebarEntry> = items
            .iter()
            .map(|conversation| SidebarEntry {
                id: conversation.id.clone(),
                title: if conversation.title.is_empty() {
                    "New conversation".to_string()
                } else {
                    conversation.title.clone()
                },
                pinned: conversation.pinned,
                unread: conversation.unread,
                updated_at: conversation.updated_at,
            })
            .collect();
        let current = current_id.lock().unwrap().clone();
        (current, entries)
    };

    while let Some(child) = list.first_child() {
        list.remove(&child);
    }

    if entries.is_empty() {
        let label = gtk4::Label::new(Some("No conversations yet"));
        label.add_css_class("dim-label");
        label.set_halign(gtk4::Align::Start);
        label.set_margin_top(12);
        label.set_margin_bottom(12);
        label.set_margin_start(12);
        label.set_margin_end(12);
        let row = gtk4::ListBoxRow::new();
        row.set_child(Some(&label));
        row.set_selectable(false);
        row.set_activatable(false);
        list.append(&row);
        return;
    }

    let pinned: Vec<&SidebarEntry> = entries.iter().filter(|entry| entry.pinned).collect();
    let pinned_expanded = PINNED_EXPANDED.load(std::sync::atomic::Ordering::Relaxed);

    // Pinned conversations live in a section that starts collapsed, so the
    // list stays short until it is opened.
    if !pinned.is_empty() {
        let header = gtk4::Box::new(gtk4::Orientation::Horizontal, 4);
        header.set_margin_top(6);
        header.set_margin_bottom(2);
        header.set_margin_start(6);

        let toggle = gtk4::Button::new();
        toggle.add_css_class("flat");
        toggle.set_icon_name(if pinned_expanded {
            "go-down-symbolic"
        } else {
            "go-next-symbolic"
        });
        toggle.set_tooltip_text(Some(if pinned_expanded {
            "Collapse pinned conversations"
        } else {
            "Expand pinned conversations"
        }));
        let label = gtk4::Label::new(Some(&format!("Pinned ({})", pinned.len())));
        label.add_css_class("sidebar-section-label");
        label.add_css_class("dim-label");
        toggle.set_child(Some(&label));

        header.append(&toggle);

        let section = gtk4::ListBoxRow::new();
        section.add_css_class("sidebar-section-row");
        section.set_child(Some(&header));
        section.set_selectable(false);
        section.set_activatable(false);
        list.append(&section);

        {
            let list = list.clone();
            let conversations = conversations.clone();
            let current_id = current_id.clone();
            toggle.connect_clicked(move |_| {
                let expanded = PINNED_EXPANDED.load(std::sync::atomic::Ordering::Relaxed);
                PINNED_EXPANDED.store(!expanded, std::sync::atomic::Ordering::Relaxed);
                refresh_sidebar(&list, &conversations, &current_id);
            });
        }

        // Rows are always present; the filter hides them while the section is
        // collapsed so search still finds pinned conversations.
        for entry in &pinned {
            append_sidebar_row(list, entry, &current);
        }
    }

    // Unpinned conversations are grouped by the local date of their last
    // activity. The bucket order matches the updated_at sort order, so the
    // rendered conversation rows still line up with the conversations vector.
    let today = local_day_number(now_millis());
    let mut groups: Vec<(DateBucket, Vec<&SidebarEntry>)> = DateBucket::ALL
        .into_iter()
        .map(|bucket| (bucket, Vec::new()))
        .collect();
    for entry in entries.iter().filter(|entry| !entry.pinned) {
        let bucket = bucket_for(entry.updated_at, today);
        if let Some((_, group)) = groups.iter_mut().find(|(kind, _)| *kind == bucket) {
            group.push(entry);
        }
    }
    for (bucket, group) in groups {
        if group.is_empty() {
            continue;
        }
        append_section_header(list, bucket.label());
        for entry in group {
            append_sidebar_row(list, entry, &current);
        }
    }
    list.invalidate_filter();
}

fn append_section_header(list: &gtk4::ListBox, text: &str) {
    let label = gtk4::Label::new(Some(text));
    label.add_css_class("sidebar-section-label");
    label.add_css_class("dim-label");
    label.set_halign(gtk4::Align::Start);
    label.set_margin_top(8);
    label.set_margin_bottom(2);
    label.set_margin_start(12);
    let section = gtk4::ListBoxRow::new();
    section.add_css_class("sidebar-section-row");
    section.set_child(Some(&label));
    section.set_selectable(false);
    section.set_activatable(false);
    list.append(&section);
}

/// One compact conversation row. Section headers are the only rows with a
/// subtitle-free layout, so titles get the full width.
pub(crate) fn append_sidebar_row(
    list: &gtk4::ListBox,
    entry: &SidebarEntry,
    current: &Option<String>,
) {
    let row = adw::ActionRow::new();
    row.set_title(&entry.title);
    row.set_tooltip_text(Some(&entry.title));
    if entry.pinned {
        row.add_css_class("pinned-row");
    }
    if entry.unread {
        row.add_css_class("unread-row");
        row.set_subtitle("● Unread reply");
    }

    let actions = gtk4::MenuButton::new();
    actions.set_icon_name("view-more-symbolic");
    actions.add_css_class("flat");
    actions.add_css_class("sidebar-actions-button");
    actions.set_valign(gtk4::Align::Center);
    actions.set_tooltip_text(Some("Conversation actions"));
    {
        let menu = gtk4::gio::Menu::new();

        let download = gtk4::gio::Menu::new();
        download.append_item(&sidebar_menu_item(
            "Download as Markdown",
            "win.sidebar-download-md",
            &entry.id,
        ));
        download.append_item(&sidebar_menu_item(
            "Download as JSON",
            "win.sidebar-download-json",
            &entry.id,
        ));
        menu.append_section(None, &download);

        let manage = gtk4::gio::Menu::new();
        manage.append_item(&sidebar_menu_item(
            if entry.pinned { "Unpin" } else { "Pin" },
            "win.sidebar-pin",
            &entry.id,
        ));
        manage.append_item(&sidebar_menu_item(
            "Rename",
            "win.sidebar-rename",
            &entry.id,
        ));
        manage.append_item(&sidebar_menu_item(
            "Delete",
            "win.sidebar-delete",
            &entry.id,
        ));
        menu.append_section(None, &manage);

        actions.set_menu_model(Some(&menu));
    }
    row.add_suffix(&actions);

    list.append(&row);
    if current.as_deref() == Some(entry.id.as_str()) {
        list.select_row(Some(&row));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn civil_day_numbers_are_consecutive() {
        assert_eq!(civil_day_number(1970, 1, 1), 0);
        assert_eq!(
            civil_day_number(2027, 1, 1) - civil_day_number(2026, 12, 31),
            1
        );
        assert_eq!(
            civil_day_number(2024, 3, 1) - civil_day_number(2024, 2, 29),
            1
        );
    }

    #[test]
    fn buckets_follow_calendar_days() {
        let today = 1000;
        assert_eq!(bucket_for_day(today, today), DateBucket::Today);
        assert_eq!(bucket_for_day(today + 1, today), DateBucket::Today);
        assert_eq!(bucket_for_day(today - 1, today), DateBucket::Yesterday);
        assert_eq!(bucket_for_day(today - 2, today), DateBucket::Previous7Days);
        assert_eq!(bucket_for_day(today - 7, today), DateBucket::Previous7Days);
        assert_eq!(bucket_for_day(today - 8, today), DateBucket::Previous30Days);
        assert_eq!(
            bucket_for_day(today - 30, today),
            DateBucket::Previous30Days
        );
        assert_eq!(bucket_for_day(today - 31, today), DateBucket::Older);
    }
}
