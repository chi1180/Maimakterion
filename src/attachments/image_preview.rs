use super::*;

pub(crate) fn show_image_preview(window: &adw::ApplicationWindow, path: &std::path::Path) {
    use super::zoomable::zoomable_image::ZoomableImage as ZoomableImageWidget;

    let texture = match gtk4::gdk::Texture::from_filename(path) {
        Ok(texture) => texture,
        Err(error) => {
            show_attachment_error(window, &format!("This image could not be opened: {error}"));
            return;
        }
    };
    let intrinsic_w = texture.width().max(1);
    let intrinsic_h = texture.height().max(1);

    let image = ZoomableImageWidget::new(&texture);
    image.set_halign(gtk4::Align::Center);
    image.set_valign(gtk4::Align::Center);

    let scroller = gtk4::ScrolledWindow::new();
    scroller.set_policy(gtk4::PolicyType::Automatic, gtk4::PolicyType::Automatic);
    scroller.set_child(Some(&image));

    let zoom_label = gtk4::Label::new(Some("100%"));
    zoom_label.set_width_chars(5);
    zoom_label.set_justify(gtk4::Justification::Center);

    let apply_zoom = {
        let image = image.clone();
        let zoom_label = zoom_label.clone();
        Rc::new(move |next: f64| {
            image.set_zoom(next);
            zoom_label.set_text(&format!("{}%", (image.zoom() * 100.0).round() as i64));
        })
    };

    let fit_zoom = {
        let scroller = scroller.clone();
        let apply_zoom = apply_zoom.clone();
        move || {
            let (viewport_w, viewport_h) = (scroller.width(), scroller.height());
            if viewport_w > 0 && viewport_h > 0 {
                apply_zoom(
                    (viewport_w as f64 / intrinsic_w as f64)
                        .min(viewport_h as f64 / intrinsic_h as f64),
                );
            }
        }
    };

    // First map: the scroller has its real allocation, so fit to it rather
    // than guessing from the requested dialog size (which the window may
    // have capped).
    {
        let fit_zoom = fit_zoom.clone();
        let image_for_map = image.clone();
        let fitted = std::cell::Cell::new(false);
        image.connect_map(move |_| {
            if !fitted.get() {
                let before = image_for_map.zoom();
                fit_zoom();
                if image_for_map.zoom() != before {
                    fitted.set(true);
                }
            }
        });
    }

    let zoom_out = gtk4::Button::from_icon_name("zoom-out-symbolic");
    zoom_out.set_tooltip_text(Some("Zoom out"));
    {
        let apply_zoom = apply_zoom.clone();
        let image = image.clone();
        zoom_out.connect_clicked(move |_| apply_zoom(image.zoom() / 1.25));
    }
    let zoom_in = gtk4::Button::from_icon_name("zoom-in-symbolic");
    zoom_in.set_tooltip_text(Some("Zoom in"));
    {
        let apply_zoom = apply_zoom.clone();
        let image = image.clone();
        zoom_in.connect_clicked(move |_| apply_zoom(image.zoom() * 1.25));
    }
    let fit_button = gtk4::Button::with_label("Fit");
    fit_button.set_tooltip_text(Some("Fit to window"));
    fit_button.connect_clicked(move |_| fit_zoom());

    let controls = gtk4::Box::new(gtk4::Orientation::Horizontal, 4);
    controls.append(&zoom_out);
    controls.append(&zoom_label);
    controls.append(&zoom_in);
    controls.append(&fit_button);

    preview_dialog(
        window,
        "Attached image",
        scroller.upcast_ref(),
        Some(controls.upcast_ref()),
    );
}
