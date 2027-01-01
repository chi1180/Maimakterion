use super::*;

pub(crate) fn append_section_header(list: &gtk4::ListBox, text: &str) {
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

