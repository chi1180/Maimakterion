use super::*;

/// Open the semantic search dialog. Typing runs a debounced hybrid search;
/// the mode switch chooses between matching messages and whole conversations,
/// and each result opens its conversation.
pub(crate) fn show_search_dialog(
    window: &adw::ApplicationWindow,
    view: &ChatView,
    indexer: &search::Indexer,
) {
    let entry = gtk4::SearchEntry::new();
    entry.set_placeholder_text(Some("Search messages"));
    entry.set_margin_top(8);
    entry.set_margin_bottom(8);
    entry.set_margin_start(12);
    entry.set_margin_end(12);

    let messages_toggle = gtk4::ToggleButton::with_label("Messages");
    let conversations_toggle = gtk4::ToggleButton::with_label("Conversations");
    conversations_toggle.set_group(Some(&messages_toggle));
    messages_toggle.set_active(true);
    let mode_box = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
    mode_box.add_css_class("linked");
    mode_box.set_halign(gtk4::Align::Center);
    mode_box.set_margin_bottom(8);
    mode_box.append(&messages_toggle);
    mode_box.append(&conversations_toggle);

    let status = gtk4::Label::new(None);
    status.add_css_class("dim-label");
    status.add_css_class("caption");
    status.set_xalign(0.0);
    status.set_margin_start(14);
    status.set_margin_end(14);
    status.set_margin_bottom(6);

    let spinner = gtk4::Spinner::new();
    spinner.set_visible(false);
    spinner.set_tooltip_text(Some("Searching"));

    let results = gtk4::ListBox::new();
    results.add_css_class("navigation-sidebar");
    results.set_selection_mode(gtk4::SelectionMode::Single);
    let scroller = gtk4::ScrolledWindow::new();
    scroller.set_child(Some(&results));
    scroller.set_vexpand(true);

    let content = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    content.append(&entry);
    content.append(&mode_box);
    content.append(&status);
    content.append(&scroller);

    let header = adw::HeaderBar::new();
    header.set_title_widget(Some(&gtk4::Label::new(Some("Search"))));
    header.pack_end(&spinner);
    let toolbar = adw::ToolbarView::new();
    toolbar.add_top_bar(&header);
    toolbar.set_content(Some(&content));

    let dialog = adw::Dialog::builder()
        .title("Search")
        .content_width(560)
        .content_height(560)
        .child(&toolbar)
        .build();

    let session = SearchSession::new(
        view.clone(),
        indexer.clone(),
        entry.clone(),
        results.clone(),
        status,
        spinner,
    );
    {
        let session = session.clone();
        entry.connect_search_changed(move |entry| session.schedule(entry.text().to_string()));
    }
    {
        let session = session.clone();
        messages_toggle.connect_toggled(move |toggle| {
            if toggle.is_active() {
                session.set_mode(SearchMode::Messages);
            }
        });
    }
    {
        let session = session.clone();
        conversations_toggle.connect_toggled(move |toggle| {
            if toggle.is_active() {
                session.set_mode(SearchMode::Conversations);
            }
        });
    }
    {
        let session = session.clone();
        let dialog = dialog.clone();
        results.connect_row_activated(move |_, row| session.activate(row, &dialog));
    }

    dialog.present(Some(window));
    entry.grab_focus();
}
