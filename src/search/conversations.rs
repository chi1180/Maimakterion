use super::*;

/// A conversation ranked by how well its matching messages answer a query.
#[derive(Clone, Debug)]
pub struct ConversationHit {
    pub conversation_id: String,
    /// Mean of each matched message's best chunk score, 0–100.
    pub score: f32,
    /// Number of distinct messages that matched.
    pub matched_messages: usize,
    /// Excerpt from the best-matching message.
    pub snippet: String,
}

/// How many chunks the conversation ranking may inspect before grouping.
pub const CONVERSATION_SEARCH_LIMIT: usize = 300;

/// Collapse message/chunk hits into one row per conversation, ordered by the
/// average score of its matched messages. When a message was split into
/// several chunks only its highest-scoring chunk counts, so long messages do
/// not outweigh short ones.
pub fn conversation_hits(hits: &[Hit], limit: usize) -> Vec<ConversationHit> {
    struct Group {
        messages: HashMap<usize, (f32, String)>,
    }

    let mut groups: HashMap<&str, Group> = HashMap::new();
    for hit in hits {
        let group = groups
            .entry(hit.conversation_id.as_str())
            .or_insert_with(|| Group {
                messages: HashMap::new(),
            });
        let replace = group
            .messages
            .get(&hit.message_index)
            .is_none_or(|(score, _)| hit.score > *score);
        if replace {
            group
                .messages
                .insert(hit.message_index, (hit.score, hit.snippet.clone()));
        }
    }

    let mut ranked: Vec<ConversationHit> = groups
        .into_iter()
        .filter_map(|(conversation_id, group)| {
            if group.messages.is_empty() {
                return None;
            }
            let matched_messages = group.messages.len();
            let (_best, snippet) = group.messages.values().fold(
                (0.0f32, String::new()),
                |(best, best_snippet), (score, snippet)| {
                    if best_snippet.is_empty() || *score > best {
                        (*score, snippet.clone())
                    } else {
                        (best, best_snippet)
                    }
                },
            );
            let total: f32 = group.messages.values().map(|(score, _)| *score).sum();
            Some(ConversationHit {
                conversation_id: conversation_id.to_string(),
                score: total / matched_messages as f32,
                matched_messages,
                snippet,
            })
        })
        .collect();
    ranked.sort_by(|a, b| {
        b.score
            .partial_cmp(&a.score)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| b.matched_messages.cmp(&a.matched_messages))
            .then_with(|| a.conversation_id.cmp(&b.conversation_id))
    });
    ranked.truncate(limit);
    ranked
}
