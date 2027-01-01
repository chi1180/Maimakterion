use super::*;
use crate::ui::details::{ContextMeter, set_think_chip};
use std::sync::{Arc, Mutex};

pub(crate) struct Composer {
    pub(crate) pending: Arc<Mutex<Vec<PendingAttachment>>>,
    pub(crate) attachment_tray: gtk4::Box,
    pub(crate) attachment_scroller: gtk4::ScrolledWindow,
    pub(crate) input_outer: gtk4::Box,
    pub(crate) text_view: gtk4::TextView,
    pub(crate) add_menu_btn: gtk4::MenuButton,
    pub(crate) model_dropdown: gtk4::DropDown,
    pub(crate) action_btn: gtk4::Button,
    pub(crate) cancel_btn: gtk4::Button,
    pub(crate) context_meter: ContextMeter,
    pub(crate) think_chip: gtk4::Button,
    pub(crate) think_action: gtk4::gio::SimpleAction,
    pub(crate) hint_label: gtk4::Label,
}

pub(crate) fn build() -> Composer {
    let input_outer = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
    input_outer.set_margin_top(8);

    // Pending attachments are shown above the composer and cleared on send.
    let pending: Arc<Mutex<Vec<PendingAttachment>>> = Arc::new(Mutex::new(Vec::new()));
    let attachment_tray = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    attachment_tray.set_margin_start(2);
    attachment_tray.set_margin_end(2);
    let attachment_scroller = gtk4::ScrolledWindow::new();
    attachment_scroller.set_policy(gtk4::PolicyType::Automatic, gtk4::PolicyType::Never);
    attachment_scroller.set_propagate_natural_height(true);
    attachment_scroller.set_child(Some(&attachment_tray));
    attachment_scroller.set_visible(false);
    input_outer.append(&attachment_scroller);

    let composer = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
    composer.add_css_class("composer");

    // Top layer: the message field spans the full width of the input box.
    let text_view = gtk4::TextView::new();
    text_view.set_wrap_mode(gtk4::WrapMode::WordChar);
    text_view.set_accepts_tab(false);
    text_view.set_hexpand(true);
    text_view.set_top_margin(4);
    text_view.set_bottom_margin(4);
    text_view.set_left_margin(6);
    text_view.set_right_margin(6);

    let entry_scrolled = gtk4::ScrolledWindow::new();
    entry_scrolled.set_min_content_height(44);
    entry_scrolled.set_max_content_height(220);
    entry_scrolled.set_propagate_natural_height(true);
    entry_scrolled.set_policy(gtk4::PolicyType::Never, gtk4::PolicyType::Automatic);
    entry_scrolled.set_hexpand(true);
    entry_scrolled.set_margin_top(2);
    entry_scrolled.set_margin_start(2);
    entry_scrolled.set_margin_end(2);
    entry_scrolled.set_child(Some(&text_view));
    composer.append(&entry_scrolled);

    // Bottom layer: add button on the left, tools grouped on the right.
    let composer_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
    composer_row.set_margin_bottom(2);
    composer_row.set_margin_start(2);
    composer_row.set_margin_end(2);

    // Left edge: one menu for files and thinking mode.
    let add_menu_btn = gtk4::MenuButton::new();
    add_menu_btn.set_icon_name("list-add-symbolic");
    add_menu_btn.set_tooltip_text(Some("Add a file or toggle thinking"));
    add_menu_btn.add_css_class("flat");
    add_menu_btn.add_css_class("round-button");
    add_menu_btn.set_valign(gtk4::Align::Center);
    {
        let menu = gtk4::gio::Menu::new();
        let file_section = gtk4::gio::Menu::new();
        file_section.append(Some("Add file…"), Some("win.add-file"));
        menu.append_section(None, &file_section);
        let mode_section = gtk4::gio::Menu::new();
        mode_section.append(Some("Thinking mode"), Some("win.thinking"));
        menu.append_section(None, &mode_section);
        add_menu_btn.set_menu_model(Some(&menu));
    }
    composer_row.append(&add_menu_btn);

    let composer_spacer = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
    composer_spacer.set_hexpand(true);
    composer_row.append(&composer_spacer);

    // Right group: model and send/stop.
    let model_dropdown = gtk4::DropDown::from_strings(&["Loading models..."]);
    model_dropdown.add_css_class("model-pill");
    model_dropdown.set_tooltip_text(Some("Select model"));
    model_dropdown.set_sensitive(false);
    model_dropdown.set_valign(gtk4::Align::Center);
    composer_row.append(&model_dropdown);

    let action_btn = gtk4::Button::from_icon_name("mail-send-symbolic");
    action_btn.set_tooltip_text(Some("Send message"));
    action_btn.add_css_class("suggested-action");
    action_btn.add_css_class("pill-button");
    action_btn.set_valign(gtk4::Align::Center);

    // Shown only while the latest prompt is being edited. It drops the
    // composer changes and restores the held user message and answer.
    let cancel_btn = gtk4::Button::with_label("Cancel");
    cancel_btn.set_tooltip_text(Some("Cancel editing and restore the last exchange"));
    cancel_btn.add_css_class("flat");
    cancel_btn.set_valign(gtk4::Align::Center);
    cancel_btn.set_visible(false);
    composer_row.append(&cancel_btn);
    composer_row.append(&action_btn);

    composer.append(&composer_row);
    input_outer.append(&composer);

    // Status bar: context usage with the thinking chip on its trailing edge,
    // then the keyboard hint.
    let status_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    status_row.add_css_class("status-bar");
    status_row.set_margin_start(6);
    status_row.set_margin_end(6);

    let context_meter = ContextMeter::new();
    status_row.append(&context_meter.button);

    let think_chip = gtk4::Button::with_label("Thinking");
    think_chip.add_css_class("chip");
    think_chip.add_css_class("think-chip");
    think_chip.set_tooltip_text(Some("Thinking mode is on. Click to turn it off."));
    set_think_chip(&think_chip, false);
    status_row.append(&think_chip);

    // Thinking is a stateful action shared by the "+" menu and the status chip.
    let think_action =
        gtk4::gio::SimpleAction::new_stateful("thinking", None, &gtk4::glib::Variant::from(true));

    let status_spacer = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
    status_spacer.set_hexpand(true);
    status_row.append(&status_spacer);

    let hint_label = gtk4::Label::new(Some("Enter to send · Shift+Enter for newline"));
    hint_label.add_css_class("dim-label");
    hint_label.add_css_class("caption");
    hint_label.set_halign(gtk4::Align::End);
    status_row.append(&hint_label);
    input_outer.append(&status_row);
    Composer {
        pending,
        attachment_tray,
        attachment_scroller,
        input_outer,
        text_view,
        add_menu_btn,
        model_dropdown,
        action_btn,
        cancel_btn,
        context_meter,
        think_chip,
        think_action,
        hint_label,
    }
}
