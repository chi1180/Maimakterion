use super::*;

#[derive(Clone)]
pub(crate) struct ContextMeter {
    progress: gtk4::ProgressBar,
    label: gtk4::Label,
    pub(crate) button: gtk4::Button,
}

impl ContextMeter {
    pub(crate) fn new() -> Self {
        let progress = gtk4::ProgressBar::new();
        progress.set_show_text(false);
        progress.set_size_request(72, 6);
        progress.set_valign(gtk4::Align::Center);
        progress.add_css_class("context-progress");

        let caption = gtk4::Label::new(Some("Context"));
        caption.add_css_class("dim-label");
        caption.add_css_class("caption");

        let label = gtk4::Label::new(Some("—%"));
        label.add_css_class("caption");

        let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
        row.append(&caption);
        row.append(&progress);
        row.append(&label);

        let button = gtk4::Button::new();
        button.set_child(Some(&row));
        button.add_css_class("flat");
        button.add_css_class("context-chip");
        button.set_tooltip_text(Some("Context window usage. Click to open Chat details."));

        Self {
            progress,
            label,
            button,
        }
    }

    pub(crate) fn update(&self, limit: u32, prompt: Option<u64>, eval: Option<u64>) {
        self.progress.remove_css_class("warn");
        self.progress.remove_css_class("danger");

        let used = prompt.unwrap_or(0) + eval.unwrap_or(0);
        if used == 0 {
            self.progress.set_fraction(0.0);
            self.label.set_text("—%");
            self.button.set_tooltip_text(Some(&format!(
                "Context window: {} tokens. No response measured yet.",
                limit
            )));
            return;
        }

        let pct = if limit > 0 {
            (used * 100 / limit as u64) as u32
        } else {
            0
        };
        let fraction = if limit > 0 {
            (used as f64 / limit as f64).clamp(0.0, 1.0)
        } else {
            0.0
        };
        self.progress.set_fraction(fraction);
        self.label.set_text(&format!("{pct}%"));
        if pct >= 100 {
            self.progress.add_css_class("danger");
        } else if pct >= 80 {
            self.progress.add_css_class("warn");
        }
        self.button.set_tooltip_text(Some(&format!(
            "Context: {used} / {limit} tokens ({pct}%). Click for the breakdown."
        )));
    }

    pub(crate) fn reset(&self, limit: u32) {
        self.update(limit, None, None);
    }
}

/// The right-hand "Chat details" panel. It is hidden by default and only shown
/// by its header toggle or the context chip; there is no edge peek.
#[derive(Clone)]
pub(crate) struct ChatDetails {
    pub(crate) revealer: gtk4::Revealer,
    pub(crate) toggle: gtk4::ToggleButton,
    pub(crate) content: gtk4::Box,
    scroller: gtk4::ScrolledWindow,
}

impl ChatDetails {
    pub(crate) fn new() -> Self {
        let toggle = gtk4::ToggleButton::new();
        toggle.set_icon_name("sidebar-show-right-symbolic");
        toggle.add_css_class("flat");
        toggle.set_tooltip_text(Some("Chat details"));

        let content = gtk4::Box::new(gtk4::Orientation::Vertical, 20);
        content.set_margin_top(4);
        content.set_margin_bottom(24);
        content.set_margin_start(16);
        content.set_margin_end(16);

        let scroller = gtk4::ScrolledWindow::new();
        scroller.set_policy(gtk4::PolicyType::Never, gtk4::PolicyType::Automatic);
        scroller.set_child(Some(&content));
        scroller.set_vexpand(true);
        scroller.set_size_request(640, -1);

        let root = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
        root.add_css_class("chat-details-panel");
        root.set_size_request(640, -1);

        let header = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
        header.set_margin_top(10);
        header.set_margin_bottom(6);
        header.set_margin_start(16);
        header.set_margin_end(8);
        let title = gtk4::Label::new(Some("Chat details"));
        title.add_css_class("heading");
        title.set_xalign(0.0);
        title.set_hexpand(true);
        header.append(&title);
        root.append(&header);
        root.append(&scroller);

        let revealer = gtk4::Revealer::new();
        revealer.set_transition_type(gtk4::RevealerTransitionType::SlideLeft);
        revealer.set_transition_duration(200);
        revealer.set_reveal_child(false);
        // The revealer inherits hexpand from the panel; left to itself it takes
        // a share of the window's extra width even while it is closed, leaving
        // empty space at the trailing edge. Opt out so a hidden panel collapses
        // to zero width instead of shifting the conversation column.
        revealer.set_hexpand(false);
        revealer.set_child(Some(&root));

        {
            let revealer = revealer.clone();
            toggle.connect_toggled(move |toggle| {
                revealer.set_reveal_child(toggle.is_active());
            });
        }

        Self {
            revealer,
            toggle,
            content,
            scroller,
        }
    }

    pub(crate) fn show(&self) {
        self.toggle.set_active(true);
    }

    /// Expand the panel and scroll its context section into view. Used by the
    /// status-bar context chip.
    pub(crate) fn focus_context(&self) {
        self.show();
        let content = self.content.clone();
        let scroller = self.scroller.clone();
        gtk4::glib::timeout_add_local_once(std::time::Duration::from_millis(80), move || {
            let mut child = content.first_child();
            while let Some(current) = child {
                if current.has_css_class("context-section") {
                    if let Some(bounds) = current.compute_bounds(&content) {
                        scroller
                            .vadjustment()
                            .set_value(f64::from((bounds.y() - 8.0).max(0.0)));
                    }
                    current.add_css_class("context-flash");
                    let current = current.clone();
                    gtk4::glib::timeout_add_local_once(
                        std::time::Duration::from_millis(900),
                        move || current.remove_css_class("context-flash"),
                    );
                    return;
                }
                child = current.next_sibling();
            }
        });
    }
}
