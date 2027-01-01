use super::*;

pub(crate) fn is_allowed_external_uri(uri: &str) -> bool {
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

pub(crate) fn configure(webview: &WebView) {
        if let Some(settings) = webkit6::prelude::WebViewExt::settings(webview) {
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
}
