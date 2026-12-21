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
fn is_allowed_external_uri(uri: &str) -> bool {
    let Some((scheme, rest)) = uri.split_once(':') else {
        return false;
    };
    if scheme.is_empty() || rest.is_empty() {
        return false;
    }
    if scheme
        .chars()
        .any(|ch| !(ch.is_ascii_alphanumeric() || matches!(ch, '+' | '-' | '.')))
    {
        return false;
    }
    matches!(
        scheme.to_ascii_lowercase().as_str(),
        "http" | "https" | "mailto"
    )
}

/// Numbers shown under one assistant answer. `None` values render as a dash.
#[derive(Clone, Debug, Default)]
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

impl ChatRenderer {
    /// Builds the WebView. `on_event` receives clipboard and message-action
    /// requests from the page.
    pub fn new(on_event: impl Fn(RendererEvent) + 'static) -> Self {
        let context = WebContext::new();

        if let Some(manager) = context.security_manager() {
            manager.register_uri_scheme_as_secure(SCHEME);
            manager.register_uri_scheme_as_local(SCHEME);
            manager.register_uri_scheme_as_cors_enabled(SCHEME);
        }

        context.register_uri_scheme(SCHEME, |request| {
            let uri = request.uri().map(|uri| uri.to_string()).unwrap_or_default();
            let path = uri
                .strip_prefix("app://")
                .and_then(|rest| rest.strip_prefix(HOST))
                .unwrap_or(&uri)
                .split(['?', '#'])
                .next()
                .filter(|path| !path.is_empty())
                .unwrap_or("/index.html");

            // Conversation attachments are served from disk, never the network.
            // The path is `<id>/<file>`; store::attachment_path rejects any
            // traversal or unexpected characters.
            if let Some(rest) = path.strip_prefix("/attachment/") {
                let mut served = false;
                if let Some((id, name)) = rest.split_once('/') {
                    if let Some(file) = crate::store::attachment_path(id, name) {
                        if let Ok(bytes) = std::fs::read(&file) {
                            let length = bytes.len() as i64;
                            let stream =
                                gio::MemoryInputStream::from_bytes(&glib::Bytes::from_owned(bytes));
                            request.finish(
                                &stream,
                                length,
                                Some(crate::store::attachment_mime(name)),
                            );
                            served = true;
                        }
                    }
                }
                if !served {
                    let stream = gio::MemoryInputStream::from_bytes(&glib::Bytes::from_static(b""));
                    request.finish(&stream, 0, Some("text/plain; charset=utf-8"));
                }
                return;
            }

            match crate::assets::lookup(path) {
                Some(asset) => {
                    let bytes = glib::Bytes::from_static(asset.bytes);
                    let stream = gio::MemoryInputStream::from_bytes(&bytes);
                    request.finish(&stream, asset.bytes.len() as i64, Some(asset.mime));
                }
                None => {
                    eprintln!("renderer: missing asset {path}");
                    let stream = gio::MemoryInputStream::from_bytes(&glib::Bytes::from_static(b""));
                    request.finish(&stream, 0, Some("text/plain; charset=utf-8"));
                }
            }
        });
        let content_manager = webkit6::UserContentManager::new();
        content_manager.register_script_message_handler(MESSAGE_HANDLER, None);

        let on_event = Arc::new(on_event);
        content_manager.connect_script_message_received(Some(MESSAGE_HANDLER), move |_, value| {
            let raw = value.to_str().to_string();
            let Ok(payload) = serde_json::from_str::<serde_json::Value>(&raw) else {
                return;
            };
            match payload.get("type").and_then(|kind| kind.as_str()) {
                Some("copy") => {
                    if let Some(text) = payload.get("text").and_then(|text| text.as_str()) {
                        (on_event)(RendererEvent::Copy(text.to_string()));
                    }
                }
                Some("action") => {
                    let index = payload
                        .get("index")
                        .and_then(|index| index.as_u64())
                        .unwrap_or(0) as usize;
                    match payload.get("action").and_then(|action| action.as_str()) {
                        Some("redo") => (on_event)(RendererEvent::Redo),
                        Some("edit") => (on_event)(RendererEvent::EditPrompt { index }),
                        Some("preview") => {
                            let position = payload
                                .get("position")
                                .and_then(|position| position.as_u64())
                                .unwrap_or(0) as usize;
                            let kind = match payload.get("kind").and_then(|kind| kind.as_str()) {
                                Some("image") => PreviewKind::Image,
                                _ => PreviewKind::Text,
                            };
                            (on_event)(RendererEvent::PreviewAttachment {
                                index,
                                kind,
                                position,
                            });
                        }
                        _ => {}
                    }
                }
                _ => {}
            }
        });

        let webview = WebView::builder()
            .web_context(&context)
            .user_content_manager(&content_manager)
            .build();

        // Let the GTK window background show through the log. This keeps the
        // message area and the composer's parent visually identical in both
        // light and dark themes.
        webview.set_background_color(&gtk4::gdk::RGBA::new(0.0, 0.0, 0.0, 0.0));

        if let Some(settings) = webkit6::prelude::WebViewExt::settings(&webview) {
            settings.set_enable_javascript(true);
            settings.set_enable_developer_extras(cfg!(debug_assertions));
            settings.set_enable_write_console_messages_to_stdout(cfg!(debug_assertions));
            settings.set_enable_smooth_scrolling(true);
            settings.set_enable_media(false);
            settings.set_enable_webaudio(false);
            // The orb is local content drawn by three.js. No network is
            // reachable from this WebView, so enabling WebGL stays contained.
            settings.set_enable_webgl(true);
            settings.set_enable_webrtc(false);
            settings.set_enable_html5_local_storage(false);
            settings.set_enable_html5_database(false);
        }

        // No page is allowed to ask for permissions (camera, geolocation, ...).
        webview.connect_permission_request(|_, request| {
            request.deny();
            true
        });

        // Keep the log on its own page. Links open in the user's browser.
        webview.connect_decide_policy(|_view, decision, decision_type| {
            if decision_type != PolicyDecisionType::NavigationAction {
                return false;
            }
            let Some(navigation) = decision.downcast_ref::<webkit6::NavigationPolicyDecision>()
            else {
                return false;
            };
            let Some(action) = navigation.navigation_action() else {
                return false;
            };
            let Some(request) = action.request() else {
                return false;
            };
            let uri = request.uri().map(|uri| uri.to_string()).unwrap_or_default();

            // Only the log page itself may load in the WebView (including
            // in-page footnote anchors). Anything else is external.
            if uri.starts_with("app://bundle/index.html") {
                return false;
            }

            if action.navigation_type() == NavigationType::LinkClicked
                && is_allowed_external_uri(&uri)
            {
                let launcher = gtk4::UriLauncher::new(&uri);
                launcher.launch(None::<&gtk4::Window>, None::<&gio::Cancellable>, |result| {
                    if let Err(error) = result {
                        eprintln!("renderer: could not open link: {error}");
                    }
                });
            }

            decision.ignore();
            true
        });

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

    pub fn widget(&self) -> &WebView {
        &self.webview
    }

    fn send(&self, script: String) {
        if !*self.loaded.lock().unwrap() {
            self.queue.lock().unwrap().push(script);
            return;
        }
        self.webview
            .evaluate_javascript(&script, None, None, None::<&gio::Cancellable>, |_| {});
    }

    fn call(&self, method: &str, argument: Option<String>) {
        let script = match argument {
            Some(argument) => {
                format!("window.maimakterion && window.maimakterion.{method}({argument});")
            }
            None => format!("window.maimakterion && window.maimakterion.{method}();"),
        };
        self.send(script);
    }

    fn call_with_string(&self, method: &str, value: &str) {
        // serde_json produces a safe JS string literal, including escapes for
        // newlines, quotes and unicode line separators.
        self.call(method, Some(serde_json::to_string(value).unwrap()));
    }

    pub fn reset(&self) {
        self.call("reset", None);
    }

    /// Scroll the message log to one message and flash it briefly.
    pub fn scroll_to_message(&self, index: usize) {
        self.call("scrollToMessage", Some(index.to_string()));
    }

    #[allow(dead_code)] // used by the debug-only demo corpus
    pub fn add_user(&self, text: &str, index: usize) {
        self.add_user_with_images(text, &[], index);
    }

    /// `images` are absolute `app://` URLs already owned by the host.
    pub fn add_user_with_images(&self, text: &str, images: &[String], index: usize) {
        self.add_user_with_attachments(text, images, &[], index);
    }

    /// `files` are the display names of text attachments; the log shows them as
    /// chips instead of the file contents.
    pub fn add_user_with_attachments(
        &self,
        text: &str,
        images: &[String],
        files: &[String],
        index: usize,
    ) {
        let text = serde_json::to_string(text).unwrap();
        let images = serde_json::to_string(images).unwrap();
        let files = serde_json::to_string(files).unwrap();
        self.call(
            "addUser",
            Some(format!("{text}, {images}, {files}, {index}")),
        );
    }

    pub fn begin_assistant(&self, index: usize) {
        self.call("beginAssistant", Some(index.to_string()));
    }

    pub fn append_delta(&self, text: &str) {
        self.call_with_string("appendDelta", text);
    }

    pub fn append_thinking(&self, text: &str) {
        self.call_with_string("appendThinking", text);
    }

    pub fn finish_assistant(&self) {
        self.call("finishAssistant", None);
    }

    /// Mirrors the composer in the latest orb: `"listening"` while the user has
    /// typed something, `"idle"` otherwise.
    pub fn set_composer_state(&self, state: &str) {
        self.call_with_string("setComposerState", state);
    }

    pub fn add_error(&self, text: &str) {
        self.call_with_string("addError", text);
    }

    /// Publishes the measured metrics for one assistant answer. `None` values
    /// are shown as a dash. The renderer keeps the numbers so it can rebuild
    /// the footer when the display preferences change.
    pub fn set_response_metrics(&self, index: usize, metrics: &ResponseFooterMetrics) {
        let payload = serde_json::json!({
            "index": index,
            "input": metrics.input,
            "output": metrics.output,
            "total": metrics.total,
            "generation": metrics.generation,
            "firstToken": metrics.first_token,
            "speed": metrics.speed,
            "promptSpeed": metrics.prompt_speed,
            "load": metrics.load,
        });
        self.call("setResponseMetrics", Some(payload.to_string()));
    }

    /// Which metrics appear under each answer, controlled from Preferences.
    pub fn set_response_display(&self, generation: bool, first_token: bool, speed: bool) {
        let payload = serde_json::json!({
            "generation": generation,
            "firstToken": first_token,
            "speed": speed,
        });
        self.call("setResponseDisplay", Some(payload.to_string()));
    }

    /// Toggles edit mode in the log, which hides edit/redo actions while the
    /// latest prompt lives in the composer instead of the conversation.
    pub fn set_editing(&self, editing: bool) {
        self.call(
            "setEditing",
            Some(if editing { "true" } else { "false" }.to_string()),
        );
    }

    pub fn set_dark(&self, dark: bool) {
        self.call_with_string("setTheme", if dark { "dark" } else { "light" });
    }

    pub fn set_font(&self, family: &str, size: f64) {
        self.call(
            "setFont",
            Some(format!(
                "{}, {}",
                serde_json::to_string(family).unwrap(),
                size
            )),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::is_allowed_external_uri;

    #[test]
    fn external_links_allow_only_web_and_mail_schemes() {
        assert!(is_allowed_external_uri("https://example.com/a?b=1"));
        assert!(is_allowed_external_uri("http://example.com"));
        assert!(is_allowed_external_uri("mailto:user@example.com"));
        assert!(is_allowed_external_uri("HTTPS://example.com"));

        assert!(!is_allowed_external_uri("file:///etc/passwd"));
        assert!(!is_allowed_external_uri("javascript:alert(1)"));
        assert!(!is_allowed_external_uri("app://bundle/index.html"));
        assert!(!is_allowed_external_uri("ftp://example.com"));
        assert!(!is_allowed_external_uri("not a uri"));
        assert!(!is_allowed_external_uri("https:"));
    }
}
