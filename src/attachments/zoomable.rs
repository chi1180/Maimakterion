use super::*;

/// An image widget zoomable over its full range: it draws its texture at
/// `zoom` × intrinsic size (centered), so wrapping it in a scroller gives
/// scroll-to-pan for free. A plain `gtk4::Picture` cannot do the zoom-out
/// half of that range.
pub(crate) mod zoomable_image {
    mod imp {
        // The glib macros expand to `glib::` paths; bring the re-export
        // into scope instead of depending on the glib crate directly.
        use gtk4::glib;
        use gtk4::prelude::*;
        use gtk4::subclass::prelude::*;
        use std::cell::{Cell, RefCell};

        #[derive(Default)]
        pub struct ZoomableImage {
            pub texture: RefCell<Option<gtk4::gdk::Texture>>,
            pub zoom: Cell<f64>,
        }

        #[gtk4::glib::object_subclass]
        impl ObjectSubclass for ZoomableImage {
            const NAME: &'static str = "MaimakterionZoomableImage";
            type Type = super::ZoomableImage;
            type ParentType = gtk4::DrawingArea;
            type Interfaces = (gtk4::Accessible, gtk4::Buildable);
        }

        impl ObjectImpl for ZoomableImage {}

        impl WidgetImpl for ZoomableImage {
            fn snapshot(&self, snapshot: &gtk4::Snapshot) {
                let Some(texture) = self.texture.borrow().clone() else {
                    return;
                };
                let scale = self.zoom.get();
                let w = (texture.width().max(1) as f64 * scale).round().max(1.0) as f32;
                let h = (texture.height().max(1) as f64 * scale).round().max(1.0) as f32;
                let obj = self.obj();
                let x = ((obj.width() as f32 - w) / 2.0).max(0.0);
                let y = ((obj.height() as f32 - h) / 2.0).max(0.0);
                snapshot.append_texture(&texture, &gtk4::graphene::Rect::new(x, y, w, h));
            }
        }

        impl DrawingAreaImpl for ZoomableImage {}

        impl AccessibleImpl for ZoomableImage {}

        impl BuildableImpl for ZoomableImage {}
    }

    gtk4::glib::wrapper! {
        pub struct ZoomableImage(ObjectSubclass<imp::ZoomableImage>)
            @extends gtk4::DrawingArea, gtk4::Widget,
            @implements gtk4::Accessible, gtk4::Buildable, gtk4::ConstraintTarget;
    }
}

impl zoomable_image::ZoomableImage {
    pub(crate) fn new(texture: &gtk4::gdk::Texture) -> Self {
        let image: Self = gtk4::glib::Object::builder().build();
        *image.imp().texture.borrow_mut() = Some(texture.clone());
        image.set_zoom(1.0);
        image
    }

    pub(crate) fn zoom(&self) -> f64 {
        self.imp().zoom.get()
    }

    pub(crate) fn set_zoom(&self, zoom: f64) {
        let zoom = zoom.clamp(0.01, 32.0);
        self.imp().zoom.set(zoom);
        let texture = self.imp().texture.borrow();
        if let Some(texture) = texture.as_ref() {
            self.set_size_request(
                (texture.width().max(1) as f64 * zoom).round().max(1.0) as i32,
                (texture.height().max(1) as f64 * zoom).round().max(1.0) as i32,
            );
        }
        self.queue_draw();
    }
}
