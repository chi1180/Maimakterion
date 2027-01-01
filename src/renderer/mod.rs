//! WebKit-based renderer for the conversation view.
//!
//! The native UI stays in GTK; only the message log is a `WebView`. Markdown,
//! math and syntax highlighting run inside the page, while the assets are
//! embedded in the binary and served over an `app://` scheme so the renderer
//! never touches the network.

use gtk4::prelude::*;
use gtk4::{gio, glib};
use std::sync::{Arc, Mutex};
use webkit6::prelude::*;
use webkit6::{LoadEvent, NavigationType, PolicyDecisionType, WebContext, WebView};

const SCHEME: &str = "app";
const HOST: &str = "bundle";
const MESSAGE_HANDLER: &str = "maimakterion";

/// Only ordinary web and mail links may be handed to the desktop launcher.
/// Web content is untrusted model output, so schemes such as `file:` or
/// `javascript:` must never reach the URI launcher.

pub struct ResponseFooterMetrics {
    pub input: Option<u64>,
    pub output: Option<u64>,
    pub total: Option<u64>,
    pub generation: Option<f64>,
    pub first_token: Option<f64>,
    pub speed: Option<f64>,
    pub prompt_speed: Option<f64>,
    pub load: Option<f64>,
}

/// Which kind of attachment a preview request refers to.
#[derive(Clone, Copy, Debug)]
pub enum PreviewKind {
    /// An inlined text file; `position` counts within the message's files.
    Text,
    /// A stored image blob; `position` counts within the message's images.
    Image,
}

/// Events the page sends back to the native UI.
#[derive(Clone, Debug)]
pub enum RendererEvent {
    /// Put text on the host clipboard.
    Copy(String),
    /// Regenerate the last assistant answer.
    Redo,
    /// Load the latest user prompt back into the composer for editing.
    EditPrompt { index: usize },
    /// Show the attachment at `position` on the user message at `index`.
    PreviewAttachment {
        index: usize,
        kind: PreviewKind,
        position: usize,
    },
}

/// Cloneable handle used from UI callbacks to drive the renderer.
#[derive(Clone)]
pub struct ChatRenderer {
    webview: WebView,
    loaded: Arc<Mutex<bool>>,
    queue: Arc<Mutex<Vec<String>>>,
}

mod api;
mod bridge;
mod scheme;
mod security;
#[cfg(test)]
mod tests;


impl ChatRenderer {
    /// Builds the WebView. `on_event` receives clipboard and message-action
    /// requests from the page.
    pub fn new(on_event: impl Fn(RendererEvent) + 'static) -> Self {
        let context = WebContext::new();
        scheme::register(&context);
        let on_event: Arc<dyn Fn(RendererEvent)> = Arc::new(on_event);
        let content_manager = bridge::content_manager(on_event);
        let webview = WebView::builder()
            .web_context(&context)
            .user_content_manager(&content_manager)
            .build();
        // WebKit paints an opaque page background by default. Make it fully
        // transparent so the GTK window background shows through behind both
        // the message log and the composer.
        webview.set_background_color(&gtk4::gdk::RGBA::new(0.0, 0.0, 0.0, 0.0));
        security::configure(&webview);
        let loaded = Arc::new(Mutex::new(false));
        let queue = Arc::new(Mutex::new(Vec::<String>::new()));
        {
            let loaded = loaded.clone();
            let queue = queue.clone();
            webview.connect_load_changed(move |view, event| {
                if event != LoadEvent::Finished {
                    return;
                }
                *loaded.lock().unwrap() = true;
                let pending: Vec<String> = queue.lock().unwrap().drain(..).collect();
                for script in pending {
                    view.evaluate_javascript(
                        &script,
                        None,
                        None,
                        None::<&gio::Cancellable>,
                        |_| {},
                    );
                }
            });
        }
        webview.load_uri(&format!("{SCHEME}://{HOST}/index.html"));
        Self {
            webview,
            loaded,
            queue,
        }
    }
}
