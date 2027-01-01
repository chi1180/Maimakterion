use super::*;

fn assistant_with(prompt: Option<u64>, eval: Option<u64>) -> store::StoredMessage {
    store::StoredMessage::new("assistant", "answer", Vec::new()).with_metrics(store::StoredMetrics {
        prompt_eval_count: prompt,
        eval_count: eval,
        ..Default::default()
    })
}

#[test]
fn latest_context_usage_tracks_turns() {
    let mut conversation = store::Conversation::new(Some("model".into()));
    assert_eq!(latest_context_usage(&conversation), None);

    conversation.push("user", "first".into());
    conversation.push_message(assistant_with(Some(100), Some(20)));
    assert_eq!(
        latest_context_usage(&conversation),
        Some((Some(100), Some(20)))
    );

    conversation.push("user", "second".into());
    conversation.push_message(assistant_with(Some(180), Some(30)));
    assert_eq!(
        latest_context_usage(&conversation),
        Some((Some(180), Some(30)))
    );
}

#[test]
fn latest_context_usage_skips_unmeasured_answers() {
    let mut conversation = store::Conversation::new(Some("model".into()));
    conversation.push("user", "first".into());
    conversation.push_message(assistant_with(Some(100), Some(20)));
    conversation.push("user", "second".into());
    conversation.push("assistant", "partial".into());

    assert_eq!(
        latest_context_usage(&conversation),
        Some((Some(100), Some(20)))
    );
}
