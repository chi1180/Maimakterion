use super::*;

impl ChatRenderer {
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
