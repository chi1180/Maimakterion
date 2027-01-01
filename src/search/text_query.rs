use super::*;

pub(crate) fn indexable_text(message: &StoredMessage) -> String {
    let text = message.content.trim();
    if !text.is_empty() {
        return text.to_string();
    }
    let mut parts: Vec<&str> = Vec::new();
    parts.extend(message.files.iter().map(String::as_str));
    parts.extend(message.images.iter().map(String::as_str));
    parts.join(" ")
}

/// Split a message body into retrieval-sized chunks.
pub fn chunk_text(text: &str) -> Vec<String> {
    let text = text.trim();
    if text.is_empty() {
        return Vec::new();
    }
    let config = ChunkConfig::new(MIN_CHUNK_CHARS..MAX_CHUNK_CHARS)
        .with_overlap(CHUNK_OVERLAP_CHARS)
        .unwrap_or_else(|_| ChunkConfig::new(MAX_CHUNK_CHARS));
    let splitter = TextSplitter::new(config);
    splitter
        .chunks(text)
        .map(|chunk| chunk.trim().to_string())
        .filter(|chunk| !chunk.is_empty())
        .collect()
}

/// FNV-1a, stable across runs so unchanged messages are not re-embedded.
pub(crate) fn content_hash(text: &str) -> i64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in text.as_bytes() {
        hash ^= *byte as u64;
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash as i64
}

/// sqlite-vec stores vectors as little-endian `f32` blobs.
pub(crate) fn vec_to_blob(vector: &[f32]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(vector.len() * 4);
    for value in vector {
        bytes.extend_from_slice(&value.to_le_bytes());
    }
    bytes
}

/// A safe FTS5 query: every term quoted so punctuation cannot break the
/// parser, joined with OR so partial matches still rank.
pub(crate) fn fts_query(text: &str) -> Option<String> {
    let terms: Vec<String> = text
        .split(|character: char| !character.is_alphanumeric() && character != '_')
        .filter(|term| term.chars().count() >= 2)
        .take(16)
        .map(|term| format!("\"{}\"", term.replace('"', "")))
        .collect();
    if terms.is_empty() {
        None
    } else {
        Some(terms.join(" OR "))
    }
}

/// A one-line excerpt for the results list, centred on the first query term
/// when one can be found.
pub(crate) fn make_snippet(text: &str, query: &str) -> String {
    let collapsed = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let total = collapsed.chars().count();
    if total <= SNIPPET_CHARS {
        return collapsed;
    }
    let start = first_term_char(text, query)
        .map(|position| position.saturating_sub(SNIPPET_CHARS / 3))
        .unwrap_or(0);
    let excerpt: String = collapsed.chars().skip(start).take(SNIPPET_CHARS).collect();
    let lead = if start > 0 { "…" } else { "" };
    let tail = if start + SNIPPET_CHARS < total {
        "…"
    } else {
        ""
    };
    format!("{lead}{excerpt}{tail}")
}

/// Character position of the first query term in `text`, if any.
pub(crate) fn first_term_char(text: &str, query: &str) -> Option<usize> {
    let lower = text.to_lowercase();
    query
        .split_whitespace()
        .filter(|term| term.chars().count() >= 2)
        .filter_map(|term| lower.find(&term.to_lowercase()))
        .min()
        .map(|byte| text[..floor_char_boundary(text, byte)].chars().count())
}

pub(crate) fn floor_char_boundary(text: &str, mut index: usize) -> usize {
    if index >= text.len() {
        return text.len();
    }
    while index > 0 && !text.is_char_boundary(index) {
        index -= 1;
    }
    index
}

