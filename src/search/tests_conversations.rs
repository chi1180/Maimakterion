use super::*;

fn hit(conversation_id: &str, message_index: usize, score: f32, snippet: &str) -> Hit {
    Hit {
        conversation_id: conversation_id.to_string(),
        message_index,
        role: "user".to_string(),
        snippet: snippet.to_string(),
        score,
    }
}

#[test]
fn conversations_rank_by_average_message_score() {
    let hits = vec![
        hit("a", 0, 80.0, "a0"),
        hit("a", 1, 60.0, "a1"),
        hit("b", 0, 90.0, "b0"),
        hit("c", 0, 50.0, "c0"),
        hit("c", 1, 70.0, "c1"),
    ];
    let ranked = conversation_hits(&hits, 10);
    assert_eq!(ranked.len(), 3);
    assert_eq!(ranked[0].conversation_id, "b");
    assert!((ranked[0].score - 90.0).abs() < 0.01);
    assert_eq!(ranked[1].conversation_id, "a");
    assert!((ranked[1].score - 70.0).abs() < 0.01);
    assert_eq!(ranked[1].matched_messages, 2);
    assert_eq!(ranked[2].conversation_id, "c");
}

#[test]
fn one_message_with_several_chunks_counts_once() {
    let hits = vec![
        hit("a", 0, 40.0, "weak chunk"),
        hit("a", 0, 90.0, "strong chunk"),
        hit("a", 1, 50.0, "other message"),
        hit("b", 0, 80.0, "b0"),
    ];
    let ranked = conversation_hits(&hits, 10);
    assert_eq!(ranked[0].conversation_id, "b");
    assert_eq!(ranked[1].conversation_id, "a");
    assert_eq!(ranked[1].matched_messages, 2);
    assert!((ranked[1].score - 70.0).abs() < 0.01);
    // The snippet comes from the best-scoring message.
    assert_eq!(ranked[1].snippet, "strong chunk");
}

#[test]
fn conversation_results_respect_the_limit() {
    let hits = vec![
        hit("a", 0, 30.0, "a"),
        hit("b", 0, 20.0, "b"),
        hit("c", 0, 10.0, "c"),
    ];
    let ranked = conversation_hits(&hits, 2);
    assert_eq!(ranked.len(), 2);
    assert_eq!(ranked[0].conversation_id, "a");
    assert_eq!(ranked[1].conversation_id, "b");
}
