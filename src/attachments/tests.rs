use super::*;

    #[test]
    fn attached_file_bodies_recovers_inlined_files_in_order() {
        let content = "look at these\n\n\
            Attached file: notes.txt\n\n```\nfirst body\n```\n\n\
            Attached file: code.md\n\n~~~~\n# has ``` fences\n~~~~";

        assert_eq!(
            attached_file_bodies(content),
            vec![
                ("notes.txt".to_string(), "first body".to_string()),
                ("code.md".to_string(), "# has ``` fences".to_string()),
            ]
        );
        assert_eq!(
            attached_file_at(content, 1),
            Some(("code.md".to_string(), "# has ``` fences".to_string()))
        );
        assert_eq!(attached_file_at(content, 2), None);
    }

    #[test]
    fn attached_file_bodies_ignores_plain_mentions() {
        let content = "the Attached file: readme is not a block\n\nno attachments here";
        assert!(attached_file_bodies(content).is_empty());
        assert!(attached_file_bodies("just a prompt").is_empty());
    }
