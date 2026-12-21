//! Small display-format helpers used by the GTK UI.

pub(crate) fn format_grouped(value: u64) -> String {
    let digits = value.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

pub(crate) fn format_compact(value: u64) -> String {
    if value >= 1_000_000 {
        format!("{value:.1}M", value = value as f64 / 1_000_000.0)
    } else if value >= 1_000 {
        format!("{value:.1}k", value = value as f64 / 1_000.0)
    } else {
        value.to_string()
    }
}

pub(crate) fn export_name(title: &str) -> String {
    let mut name: String = title
        .chars()
        .map(|character| {
            if character.is_alphanumeric() || character == '-' || character == '_' {
                character
            } else {
                '-'
            }
        })
        .collect();
    while name.contains("--") {
        name = name.replace("--", "-");
    }
    let name = name.trim_matches('-');
    if name.is_empty() {
        "conversation".to_string()
    } else {
        name.chars().take(60).collect()
    }
}
