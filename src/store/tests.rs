    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let unique = format!(
            "maimakterion-test-{}-{}-{}",
            std::process::id(),
            now_millis(),
            name
        );
        let dir = std::env::temp_dir().join(unique);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn saves_loads_orders_and_deletes() {
        let dir = temp_dir("roundtrip");

        let mut first = Conversation::new(Some("model-a".to_string()));
        first.id = "first".to_string();
        first.set_title_from("First conversation");
        first.push("user", "hello".to_string());
        first.updated_at = 10;

        let mut second = Conversation::new(None);
        second.id = "second".to_string();
        second.set_title_from("Second conversation");
        second.push("assistant", "hi".to_string());
        second.updated_at = 20;

        save_in(&dir, &first).unwrap();
        save_in(&dir, &second).unwrap();

        let loaded = load_all_in(&dir);
        assert_eq!(loaded.len(), 2);
        assert_eq!(loaded[0].id, "second");
        assert_eq!(loaded[1].id, "first");
        assert_eq!(loaded[1].model.as_deref(), Some("model-a"));
        assert_eq!(loaded[1].messages[0].content, "hello");

        fs::remove_file(dir.join("second.json")).unwrap();
        let loaded = load_all_in(&dir);
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].id, "first");

        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn skips_unsafe_ids() {
        let dir = temp_dir("unsafe");
        let mut conversation = Conversation::new(None);
        conversation.id = "../escape".to_string();
        let bytes = serde_json::to_vec(&conversation).unwrap();
        fs::write(dir.join("bad.json"), bytes).unwrap();

        assert!(load_all_in(&dir).is_empty());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn title_is_derived_from_the_first_line() {
        let mut conversation = Conversation::new(None);
        conversation.set_title_from("  First line\nsecond line");
        assert_eq!(conversation.title, "First line");

        let long = "x".repeat(100);
        let mut conversation = Conversation::new(None);
        conversation.set_title_from(&long);
        assert_eq!(conversation.title.chars().count(), 61);
        assert!(conversation.title.ends_with('…'));
    }

    #[test]
    fn attachment_paths_reject_traversal() {
        assert!(attachment_path("conversation", "image.png").is_some());
        assert!(attachment_path("conversation", "../escape.png").is_none());
        assert!(attachment_path("conversation", "a/b.png").is_none());
        assert!(attachment_path("../conversation", "image.png").is_none());
        assert!(attachment_path("conversation", "").is_none());
        assert_eq!(attachment_mime("photo.PNG"), "image/png");
        assert_eq!(attachment_mime("notes.txt"), "application/octet-stream");
    }

    #[test]
    fn messages_default_to_no_images() {
        let message: StoredMessage =
            serde_json::from_str(r#"{"role":"user","content":"hi"}"#).unwrap();
        assert!(message.images.is_empty());

        let message: StoredMessage =
            serde_json::from_str(r#"{"role":"user","content":"hi","images":["a.png"]}"#).unwrap();
        assert_eq!(message.images, vec!["a.png".to_string()]);
    }

    #[test]
    fn shown_text_hides_inlined_files() {
        let message = StoredMessage::new("user", "just a prompt", Vec::new());
        assert_eq!(message.shown_text(), "just a prompt");

        let message = StoredMessage::new(
            "user",
            "look\n\nAttached file: notes.txt\n\n```\nsecret\n```",
            Vec::new(),
        )
        .with_attachments("look", vec!["notes.txt".to_string()]);
        assert_eq!(message.shown_text(), "look");
        assert_eq!(message.files, vec!["notes.txt".to_string()]);
    }

    #[test]
    fn metrics_survive_a_round_trip() {
        let mut conversation = Conversation::new(None);
        conversation.push_message(
            StoredMessage::new("assistant", "hi", Vec::new()).with_metrics(StoredMetrics {
                prompt_eval_count: Some(10),
                eval_count: Some(4),
                eval_duration: Some(2_000_000_000),
                first_content_token_secs: Some(0.25),
                ..Default::default()
            }),
        );
        let bytes = serde_json::to_vec(&conversation).unwrap();
        let back: Conversation = serde_json::from_slice(&bytes).unwrap();
        let metrics = back.messages[0].metrics.as_ref().unwrap();
        assert_eq!(metrics.prompt_eval_count, Some(10));
        assert_eq!(metrics.eval_count, Some(4));
        assert_eq!(metrics.eval_duration, Some(2_000_000_000));
        assert_eq!(metrics.first_content_token_secs, Some(0.25));
    }

    #[test]
    fn pinned_conversations_sort_first() {
        let mut older = Conversation::new(None);
        older.id = "older".to_string();
        older.updated_at = 10;

        let mut newer = Conversation::new(None);
        newer.id = "newer".to_string();
        newer.updated_at = 20;

        let mut pinned = Conversation::new(None);
        pinned.id = "pinned".to_string();
        pinned.updated_at = 1;
        pinned.pinned = true;

        let mut items = vec![older, newer, pinned];
        Conversation::sort(&mut items);
        let ids: Vec<&str> = items.iter().map(|item| item.id.as_str()).collect();
        assert_eq!(ids, vec!["pinned", "newer", "older"]);
    }

    #[test]
    fn markdown_export_includes_roles_and_images() {
        let mut conversation = Conversation::new(Some("model-a".to_string()));
        conversation.title = "Hello".to_string();
        conversation.push("user", "Hi there".to_string());
        conversation.messages[0]
            .images
            .push("photo.png".to_string());
        conversation.push("assistant", "Hello!".to_string());

        let markdown = conversation.to_markdown();
        assert!(markdown.starts_with("# Hello\n"));
        assert!(markdown.contains("_Model: model-a_"));
        assert!(markdown.contains("## User"));
        assert!(markdown.contains("![Attached image](attachments/photo.png)"));
        assert!(markdown.contains("## Assistant"));
        assert!(markdown.contains("Hello!"));
    }
