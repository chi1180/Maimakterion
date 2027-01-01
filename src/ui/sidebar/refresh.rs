use super::*;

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

