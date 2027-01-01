/// Fence a file body with a marker that cannot collide with its contents.
pub(crate) fn fenced_block(text: &str) -> String {
    let fence = if text.contains("```") { "~~~~" } else { "```" };
    format!("{fence}\n{text}\n{fence}")
}

/// The bodies of the text attachments inlined into a stored user message,
/// in order, as `(display name, body)` pairs. This mirrors the format
/// written at send time (`Attached file: <name>` followed by a fenced
/// block), which is the only place a text attachment's body is kept.
pub(crate) fn attached_file_bodies(content: &str) -> Vec<(String, String)> {
    const HEADER: &str = "Attached file: ";
    let mut blocks = Vec::new();
    let mut rest = content;
    while let Some(start) = rest.find(HEADER) {
        let after_header = &rest[start + HEADER.len()..];
        let Some(name_end) = after_header.find("\n\n") else {
            break;
        };
        let name = &after_header[..name_end];
        let fenced = &after_header[name_end + 2..];
        let Some(fence_end) = fenced.find('\n') else {
            break;
        };
        let fence = &fenced[..fence_end];
        if fence != "```" && fence != "~~~~" {
            // Not a block we wrote (e.g. the user's own words); keep
            // scanning after this mention.
            rest = after_header;
            continue;
        }
        let body_and_rest = &fenced[fence_end + 1..];
        let closing = format!("\n{fence}");
        let Some(end) = body_and_rest.find(&closing) else {
            break;
        };
        blocks.push((name.to_string(), body_and_rest[..end].to_string()));
        rest = &body_and_rest[end + closing.len()..];
    }
    blocks
}

/// The `position`-th inlined text attachment of a stored user message.
pub(crate) fn attached_file_at(content: &str, position: usize) -> Option<(String, String)> {
    attached_file_bodies(content).into_iter().nth(position)
}
