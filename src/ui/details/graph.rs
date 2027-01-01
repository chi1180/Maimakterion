use super::*;

const CONTEXT_USER_COLOR: (f64, f64, f64) = (0.208, 0.518, 0.894);
const CONTEXT_ASSISTANT_COLOR: (f64, f64, f64) = (0.569, 0.255, 0.675);

pub(crate) fn rounded_bar_path(cr: &gtk4::cairo::Context, width: f64, height: f64, radius: f64) {
    let radius = radius.min(width / 2.0).min(height / 2.0);
    cr.new_sub_path();
    cr.arc(
        width - radius,
        radius,
        radius,
        -std::f64::consts::FRAC_PI_2,
        0.0,
    );
    cr.arc(
        width - radius,
        height - radius,
        radius,
        0.0,
        std::f64::consts::FRAC_PI_2,
    );
    cr.arc(
        radius,
        height - radius,
        radius,
        std::f64::consts::FRAC_PI_2,
        std::f64::consts::PI,
    );
    cr.arc(
        radius,
        radius,
        radius,
        std::f64::consts::PI,
        1.5 * std::f64::consts::PI,
    );
    cr.close_path();
}

/// Stacked context bar: the user's share, the assistant's share, and the free
/// remainder of the context window.
pub(crate) fn context_graph(user: f64, assistant: f64) -> gtk4::DrawingArea {
    let area = gtk4::DrawingArea::new();
    area.set_content_height(12);
    area.set_hexpand(true);
    area.add_css_class("context-graph");
    area.set_draw_func(move |_, cr, width, height| {
        let width = width as f64;
        let height = height as f64;
        rounded_bar_path(cr, width, height, height / 2.0);
        cr.clip();
        cr.set_source_rgba(0.5, 0.5, 0.5, 0.18);
        cr.rectangle(0.0, 0.0, width, height);
        let _ = cr.fill();

        let mut x = 0.0;
        for (fraction, color) in [
            (user, CONTEXT_USER_COLOR),
            (assistant, CONTEXT_ASSISTANT_COLOR),
        ] {
            let segment = width * fraction.clamp(0.0, 1.0);
            if segment <= 0.0 {
                continue;
            }
            cr.set_source_rgb(color.0, color.1, color.2);
            cr.rectangle(x, 0.0, segment, height);
            let _ = cr.fill();
            x += segment;
        }
    });
    area
}

pub(crate) fn context_legend_row(class: &str, title: &str, tokens: u64, limit: u64) -> gtk4::Box {
    let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    row.set_margin_top(3);
    row.set_margin_bottom(3);
    let dot = gtk4::Label::new(Some("●"));
    dot.add_css_class("context-swatch");
    dot.add_css_class(class);
    let title = detail_text(title, "");
    title.set_hexpand(true);
    let percent = if limit > 0 {
        (tokens as f64 / limit as f64 * 100.0).clamp(0.0, 100.0)
    } else {
        0.0
    };
    let value = detail_text(
        &format!("{} · {:.0}%", format_grouped(tokens), percent),
        "caption",
    );
    value.add_css_class("dim-label");
    row.append(&dot);
    row.append(&title);
    row.append(&value);
    row
}

pub(crate) fn message_preview(content: &str) -> String {
    let line = content
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or("");
    let mut preview: String = line.chars().take(70).collect();
    if line.chars().count() > 70 {
        preview.push('…');
    }
    preview
}
