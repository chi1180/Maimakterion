use super::*;
use crate::ui::details::ChatDetails;
use crate::ui::sidebar::{PINNED_EXPANDED, refresh_sidebar};
use crate::store;
use libadwaita as adw;
use std::sync::{Arc, Mutex};

pub(crate) struct Shell {
    pub(crate) window: adw::ApplicationWindow,
    pub(crate) new_chat_btn: gtk4::Button,
    pub(crate) search_btn: gtk4::Button,
    pub(crate) sidebar_toggle: gtk4::ToggleButton,
    pub(crate) sidebar_box: gtk4::Box,
    pub(crate) sidebar_list: gtk4::ListBox,
    pub(crate) split: adw::OverlaySplitView,
    pub(crate) toolbar_view: adw::ToolbarView,
    pub(crate) chat_details: ChatDetails,
}

pub(crate) fn build(
    app: &adw::Application,
    conversations: &Arc<Mutex<Vec<store::Conversation>>>,
    current_id: &Arc<Mutex<Option<String>>>,
) -> Shell {
    let window = adw::ApplicationWindow::builder()
        .application(app)
        .title("Maimakterion")
        .default_width(1100)
        .default_height(720)
        .build();

    let toolbar_view = adw::ToolbarView::new();
    let header = adw::HeaderBar::new();
    header.set_title_widget(Some(&adw::WindowTitle::new("Maimakterion", "Chat")));

    let new_chat_btn = gtk4::Button::from_icon_name("list-add-symbolic");
    new_chat_btn.set_tooltip_text(Some("New chat"));
    header.pack_start(&new_chat_btn);

    let search_btn = gtk4::Button::from_icon_name("edit-find-symbolic");
    search_btn.set_tooltip_text(Some("Search (Ctrl+Shift+F)"));
    header.pack_start(&search_btn);

    let menu_btn = gtk4::MenuButton::new();
    menu_btn.set_icon_name("open-menu-symbolic");
    {
        let menu = gtk4::gio::Menu::new();
        let conversation_menu = gtk4::gio::Menu::new();
        conversation_menu.append(Some("Rename Conversation"), Some("win.rename-conversation"));
        conversation_menu.append(Some("Delete Conversation"), Some("win.delete-conversation"));
        menu.append_section(None, &conversation_menu);
        let app_menu = gtk4::gio::Menu::new();
        app_menu.append(Some("Search…"), Some("win.search"));
        app_menu.append(Some("Preferences…"), Some("win.preferences"));
        menu.append_section(None, &app_menu);
        menu_btn.set_menu_model(Some(&menu));
    }
    header.pack_end(&menu_btn);

    // Right-hand details panel. Its toggle lives in the main header so it is
    // reachable from every conversation state.
    let chat_details = ChatDetails::new();
    header.pack_end(&chat_details.toggle);

    toolbar_view.add_top_bar(&header);

    let split = adw::OverlaySplitView::new();
    split.set_sidebar_width_fraction(0.28);
    split.set_min_sidebar_width(220.0);
    split.set_max_sidebar_width(420.0);

    // One toggle can hide the conversation list and bring it back.
    let sidebar_toggle = gtk4::ToggleButton::new();
    sidebar_toggle.set_icon_name("sidebar-show-symbolic");
    sidebar_toggle.add_css_class("flat");
    sidebar_toggle.set_active(true);
    sidebar_toggle.set_tooltip_text(Some("Show or hide the conversation list"));
    header.pack_start(&sidebar_toggle);
    {
        let split = split.clone();
        sidebar_toggle.connect_toggled(move |toggle| {
            split.set_show_sidebar(toggle.is_active());
        });
    }
    {
        let toggle = sidebar_toggle.clone();
        split.connect_show_sidebar_notify(move |split| {
            let shown = split.shows_sidebar();
            if toggle.is_active() != shown {
                toggle.set_active(shown);
            }
        });
    }

    let sidebar_box = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    sidebar_box.add_css_class("sidebar-root");
    let sidebar_header = adw::HeaderBar::new();
    sidebar_header.add_css_class("flat");
    sidebar_header.set_show_end_title_buttons(false);
    sidebar_header.set_show_start_title_buttons(false);
    sidebar_header.set_title_widget(Some(&adw::WindowTitle::new("Conversations", "")));

    sidebar_box.append(&sidebar_header);

    let sidebar_list = gtk4::ListBox::new();
    sidebar_list.add_css_class("navigation-sidebar");
    sidebar_list.add_css_class("sidebar-list");
    sidebar_list.set_selection_mode(gtk4::SelectionMode::Single);
    sidebar_list.set_filter_func(move |row| {
        // Pinned rows stay in the list so row positions still match the
        // conversations vector; the filter hides them while collapsed.
        !(row.has_css_class("pinned-row")
            && !PINNED_EXPANDED.load(std::sync::atomic::Ordering::Relaxed))
    });

    refresh_sidebar(&sidebar_list, &conversations, &current_id);
    let scrolled_sidebar = gtk4::ScrolledWindow::new();
    scrolled_sidebar.set_child(Some(&sidebar_list));
    scrolled_sidebar.set_vexpand(true);
    scrolled_sidebar.set_margin_top(6);
    scrolled_sidebar.set_margin_bottom(10);
    scrolled_sidebar.set_margin_start(8);
    scrolled_sidebar.set_margin_end(8);
    sidebar_box.append(&scrolled_sidebar);
    split.set_sidebar(Some(&sidebar_box));
    Shell {
        window,
        new_chat_btn,
        search_btn,
        sidebar_toggle,
        sidebar_box,
        sidebar_list,
        split,
        toolbar_view,
        chat_details,
    }
}
