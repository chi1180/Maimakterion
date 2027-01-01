//! Application CSS installed at startup.

pub(crate) fn install() {
    let css_provider = gtk4::CssProvider::new();
    css_provider.load_from_string(
        r#"
        .composer {
            /* Match the transparent message WebView, which shows the window
               background behind it. */
            background-color: transparent;
            border: 1px solid @borders;
            border-radius: 20px;
            padding: 6px 8px;
        }
        .composer textview,
        .composer textview > text {
            background-color: transparent;
        }
        .composer:focus-within {
            border-color: @theme_selected_bg_color;
            border-width: 2px;
            padding: 5px 7px;
        }
        .pill-button {
            border-radius: 9999px;
            min-width: 36px;
            min-height: 36px;
            padding: 0;
        }
        .round-button {
            border-radius: 9999px;
            min-width: 36px;
            min-height: 36px;
            padding: 0;
        }
        .model-pill {
            border-radius: 9999px;
            padding-left: 12px;
            padding-right: 12px;
        }
        .attachment-chip {
            background-color: @theme_base_color;
            border: 1px solid @borders;
            border-radius: 10px;
            padding: 3px 5px;
        }
        .attachment-chip picture {
            border-radius: 6px;
        }
        .status-bar {
            padding: 0 4px;
        }
        .sidebar-root {
            background-color: @sidebar_bg_color;
        }
        .sidebar-root headerbar.flat {
            background: none;
            box-shadow: none;
        }
        .chat-webview {
            background-color: transparent;
        }
        .chip {
            border-radius: 9999px;
            min-height: 26px;
            padding: 0 10px;
        }
        .think-chip {
            background-color: @accent_bg_color;
            color: @accent_fg_color;
            border: none;
        }
        .think-chip:hover {
            background-color: shade(@accent_bg_color, 1.08);
        }
        .context-chip {
            border-radius: 9999px;
            padding: 2px 10px;
            min-height: 26px;
        }
        .context-progress {
            min-height: 6px;
            min-width: 72px;
            border-radius: 9999px;
        }
        .context-progress trough {
            min-height: 6px;
            border-radius: 9999px;
        }
        .context-progress progress {
            min-height: 6px;
            border-radius: 9999px;
            background-color: @accent_bg_color;
        }
        .context-progress.warn progress {
            background-color: @warning_bg_color;
        }
        .context-progress.danger progress {
            background-color: @error_bg_color;
        }
        .detail-stat {
            background-color: alpha(@theme_fg_color, 0.07);
            border-radius: 12px;
            padding: 10px 12px;
        }
        .detail-card {
            background-color: alpha(@theme_fg_color, 0.055);
            border-radius: 12px;
            padding: 10px 14px;
        }
        .detail-bar trough {
            min-height: 5px;
            border-radius: 9999px;
            background-color: alpha(@theme_fg_color, 0.12);
        }
        .detail-bar progress {
            min-height: 5px;
            border-radius: 9999px;
            background-color: @accent_bg_color;
        }
        .detail-chevron {
            min-width: 26px;
            min-height: 26px;
            padding: 0;
        }
        .detail-separator {
            min-height: 1px;
            background-color: alpha(@theme_fg_color, 0.1);
        }
        .detail-stat-icon {
            color: @accent_color;
        }
        .chat-details-panel {
            background-color: @sidebar_bg_color;
            border-left: 1px solid @borders;
        }
        .context-section {
            padding: 8px;
            margin: -8px;
            border-radius: 14px;
            transition: background-color 300ms ease;
        }
        .context-section.context-flash {
            background-color: alpha(@accent_bg_color, 0.18);
        }
        .context-graph {
            margin-top: 2px;
            margin-bottom: 6px;
        }
        .context-swatch {
            font-size: 12px;
            min-width: 14px;
        }
        .context-swatch-user {
            color: #3584e4;
        }
        .context-swatch-assistant {
            color: #9141ac;
        }
        .context-swatch-free {
            color: alpha(@theme_fg_color, 0.35);
        }
        .sidebar-list row {
            min-height: 30px;
        }
        .sidebar-list row label.title {
            font-size: 0.93em;
        }
        .sidebar-list row.unread-row label.title {
            font-weight: 700;
        }
        .sidebar-list row.unread-row label.subtitle {
            color: @accent_color;
            font-weight: 600;
            font-size: 0.78em;
        }
        .sidebar-actions-button {
            min-width: 26px;
            min-height: 26px;
            padding: 0;
            border-radius: 7px;
        }
        .sidebar-section-row {
            background: none;
        }
        .sidebar-section-row:hover {
            background: none;
        }
        .sidebar-section-row button {
            min-height: 22px;
            padding: 2px 6px;
            border-radius: 6px;
        }
        .sidebar-section-label {
            font-size: 0.72em;
            font-weight: 700;
            letter-spacing: 0.06em;
        }
        .search-score {
            font-feature-settings: "tnum";
            border-radius: 9999px;
            padding: 1px 8px;
            background-color: alpha(@theme_fg_color, 0.08);
        }
        .search-score.high {
            background-color: alpha(@accent_bg_color, 0.25);
            color: @accent_color;
        }
        "#,
    );
    if let Some(display) = gtk4::gdk::Display::default() {
        gtk4::style_context_add_provider_for_display(
            &display,
            &css_provider,
            gtk4::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );
    }
}
