use super::*;


    fn temp_path(name: &str) -> PathBuf {
        let unique = format!(
            "maimakterion-search-{}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|duration| duration.as_nanos())
                .unwrap_or(0),
            name
        );
        std::env::temp_dir().join(unique).join("search.db")
    }

    fn conversation(messages: &[(&str, &str)]) -> Conversation {
        let mut conversation = Conversation::new(Some("model".to_string()));
        conversation.id = "conv".to_string();
        conversation.updated_at = 1;
        for (role, content) in messages {
            conversation.push(role, (*content).to_string());
        }
        conversation
    }

    fn vector(seed: f32) -> Vec<f32> {
        // A deterministic unit-ish vector that varies with `seed`.
        let mut vector = vec![0.0f32; EMBED_DIM];
        for (index, value) in vector.iter_mut().enumerate() {
            *value = ((index as f32 + seed) * 0.001).sin();
        }
        let norm = vector.iter().map(|value| value * value).sum::<f32>().sqrt();
        for value in &mut vector {
            *value /= norm;
        }
        vector
    }

    #[test]
    fn chunks_long_text_within_bounds() {
        let text = "sentence. ".repeat(1000);
        let chunks = chunk_text(&text);
        assert!(chunks.len() > 1);
        for chunk in &chunks {
            assert!(chunk.chars().count() <= MAX_CHUNK_CHARS + CHUNK_OVERLAP_CHARS);
        }
    }

    #[test]
    fn chunking_skips_blank_text() {
        assert!(chunk_text("   \n  ").is_empty());
    }

    #[test]
    fn hash_is_stable_and_sensitive() {
        assert_eq!(content_hash("hello"), content_hash("hello"));
        assert_ne!(content_hash("hello"), content_hash("hello!"));
    }

    #[test]
    fn blob_is_little_endian() {
        let blob = vec_to_blob(&[1.0f32, -2.0f32]);
        assert_eq!(blob.len(), 8);
        assert_eq!(&blob[0..4], &1.0f32.to_le_bytes());
        assert_eq!(&blob[4..8], &(-2.0f32).to_le_bytes());
    }

    #[test]
    fn fts_query_quotes_and_joins_terms() {
        assert_eq!(
            fts_query("hello world").as_deref(),
            Some("\"hello\" OR \"world\"")
        );
        // Punctuation cannot break the parser and single letters are dropped.
        assert_eq!(
            fts_query("a; DROP TABLE").as_deref(),
            Some("\"DROP\" OR \"TABLE\"")
        );
        assert_eq!(fts_query("!!!"), None);
    }

    #[test]
    fn snippet_is_bounded() {
        let long = "word ".repeat(500);
        let snippet = make_snippet(&long, "word");
        assert!(snippet.chars().count() <= SNIPPET_CHARS + 2);
        assert_eq!(make_snippet("short", "x"), "short");
    }

    #[test]
    fn plan_only_embeds_changed_messages() {
        let mut index = SearchIndex::open_in_memory().unwrap();
        let conversation =
            conversation(&[("user", "first question"), ("assistant", "first answer")]);
        let plan = index.plan(&conversation).unwrap();
        assert_eq!(plan.pending.len(), 2);

        // Store the plan so the next pass sees the messages as unchanged.
        let embeddings = vec![vector(1.0), vector(2.0)];
        index
            .apply(
                &conversation.id,
                conversation.updated_at,
                &plan,
                &embeddings,
            )
            .unwrap();

        let again = index.plan(&conversation).unwrap();
        assert!(again.is_empty());

        // Appending a message only queues the new one.
        let mut grown = conversation.clone();
        grown.push("user", "second question".to_string());
        let plan = index.plan(&grown).unwrap();
        assert_eq!(plan.pending.len(), 1);
        assert_eq!(plan.pending[0].index, 2);

        // Truncating removes the chunks of the dropped message.
        let mut truncated = conversation.clone();
        truncated.messages.truncate(1);
        let plan = index.plan(&truncated).unwrap();
        assert_eq!(plan.removed, vec![1]);
    }


#[path = "tests_search.rs"]
mod search_tests;

#[path = "tests_conversations.rs"]
mod conversation_tests;
