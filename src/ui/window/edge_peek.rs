use gtk4::prelude::*;
use libadwaita as adw;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

pub(crate) fn install(
    window: &adw::ApplicationWindow,
    sidebar_box: &gtk4::Box,
    sidebar_toggle: &gtk4::ToggleButton,
) {
    let window = window.clone();
    let sidebar_box = sidebar_box.clone();
    let sidebar_toggle = sidebar_toggle.clone();
    // Edge reveal: bringing the pointer to the left window edge peeks the
    // conversation list, which collapses again once the pointer moves away.
    // The details panel is only opened and closed from its header toggle.
    {
        const EDGE: f64 = 4.0;
        const HIDE_AFTER_MS: u64 = 480;

        let left_auto = Rc::new(Cell::new(false));
        let left_timer: Rc<RefCell<Option<gtk4::glib::SourceId>>> = Rc::new(RefCell::new(None));
        let last_x = Rc::new(Cell::new(-1.0));

        let motion = gtk4::EventControllerMotion::new();
        // Watch the pointer before the WebView consumes motion events.
        motion.set_propagation_phase(gtk4::PropagationPhase::Capture);
        {
            let window = window.clone();
            let sidebar_box = sidebar_box.clone();
            let sidebar_toggle = sidebar_toggle.clone();
            let left_auto = left_auto.clone();
            let left_timer = left_timer.clone();
            let last_x = last_x.clone();
            motion.connect_motion(move |_, x, _y| {
                last_x.set(x);

                // Left edge -> conversation list.
                if x <= EDGE {
                    if let Some(id) = left_timer.borrow_mut().take() {
                        id.remove();
                    }
                    if !sidebar_toggle.is_active() {
                        sidebar_toggle.set_active(true);
                        left_auto.set(true);
                    }
                } else if left_auto.get() {
                    let shown_width = if sidebar_toggle.is_active() {
                        f64::from(sidebar_box.width())
                    } else {
                        0.0
                    };
                    if x > shown_width + 12.0 {
                        if left_timer.borrow().is_none() {
                            let window_timer = window.clone();
                            let sidebar_box_timer = sidebar_box.clone();
                            let sidebar_toggle_timer = sidebar_toggle.clone();
                            let left_auto_timer = left_auto.clone();
                            let timer_slot = left_timer.clone();
                            let last_x_timer = last_x.clone();
                            let id = gtk4::glib::timeout_add_local_once(
                                std::time::Duration::from_millis(HIDE_AFTER_MS),
                                move || {
                                    *timer_slot.borrow_mut() = None;
                                    if !left_auto_timer.get() {
                                        return;
                                    }
                                    // The panel may have finished its slide
                                    // since the timer was scheduled, so check
                                    // the live geometry before hiding.
                                    let x = last_x_timer.get();
                                    let shown = sidebar_toggle_timer.is_active();
                                    let panel = if shown {
                                        f64::from(sidebar_box_timer.width())
                                    } else {
                                        0.0
                                    };
                                    let hot = x <= EDGE || (shown && x <= panel + 12.0);
                                    if !hot && window_timer.width() > 0 {
                                        sidebar_toggle_timer.set_active(false);
                                        left_auto_timer.set(false);
                                    }
                                },
                            );
                            *left_timer.borrow_mut() = Some(id);
                        }
                    } else if let Some(id) = left_timer.borrow_mut().take() {
                        id.remove();
                    }
                }
            });
        }
        {
            let sidebar_box = sidebar_box.clone();
            let sidebar_toggle = sidebar_toggle.clone();
            let left_auto = left_auto.clone();
            let last_x = last_x.clone();
            motion.connect_leave(move |_| {
                let x = last_x.get();
                // Moving into a popover also counts as leaving the window, so
                // ignore a leave that happens over the open panel itself.
                if left_auto.get() && (x <= EDGE || x > f64::from(sidebar_box.width()) + 12.0) {
                    sidebar_toggle.set_active(false);
                    left_auto.set(false);
                }
            });
        }
        window.add_controller(motion);
    }
}
