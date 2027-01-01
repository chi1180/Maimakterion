use super::*;


    #[test]
    fn vector_search_returns_the_nearest_chunk() {
        let mut index = SearchIndex::open_in_memory().unwrap();
        let conversation = conversation(&[("user", "the cat sat"), ("assistant", "the dog ran")]);
        let plan = index.plan(&conversation).unwrap();
        let embeddings = vec![vector(0.0), vector(10.0)];
        index
            .apply(
                &conversation.id,
                conversation.updated_at,
                &plan,
                &embeddings,
            )
            .unwrap();

        let hits = index.search_vectors(&vector(0.01), 2).unwrap();
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].message_index, 0);
        assert_eq!(hits[0].text, "the cat sat");
    }

    #[test]
    fn keyword_search_matches_exact_words() {
        let mut index = SearchIndex::open_in_memory().unwrap();
        let conversation = conversation(&[
            ("user", "how do I configure sqlite_vec?"),
            ("assistant", "unrelated text"),
        ]);
        let plan = index.plan(&conversation).unwrap();
        let embeddings = vec![vector(0.0), vector(1.0)];
        index
            .apply(
                &conversation.id,
                conversation.updated_at,
                &plan,
                &embeddings,
            )
            .unwrap();

        let hits = index.search_keywords("sqlite_vec", 5).unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].message_index, 0);
    }

    #[test]
    fn blob_round_trips_and_cosine_is_correct() {
        let original = vec![0.1f32, -0.5, 2.0, 0.0];
        assert_eq!(blob_to_vec(&vec_to_blob(&original)), original);
        assert!((cosine_similarity(&[1.0, 0.0], &[1.0, 0.0]) - 1.0).abs() < 1e-6);
        assert!(cosine_similarity(&[1.0, 0.0], &[0.0, 1.0]).abs() < 1e-6);
        assert_eq!(cosine_similarity(&[0.0, 0.0], &[1.0, 0.0]), 0.0);
    }

    #[test]
    fn search_reports_a_similarity_score() {
        let mut index = SearchIndex::open_in_memory().unwrap();
        let conversation = conversation(&[("user", "alpha topic"), ("assistant", "beta topic")]);
        let plan = index.plan(&conversation).unwrap();
        index
            .apply(
                &conversation.id,
                conversation.updated_at,
                &plan,
                &[vector(0.0), vector(5.0)],
            )
            .unwrap();

        // The query is identical to the first chunk's stored vector, so its
        // cosine similarity — and therefore its score — is 100.
        let hits = index.search("alpha", &vector(0.0), 5).unwrap();
        assert_eq!(hits[0].message_index, 0);
        assert!(
            (hits[0].score - 100.0).abs() < 0.5,
            "score was {}",
            hits[0].score
        );
        assert!(hits.iter().all(|hit| (0.0..=100.0).contains(&hit.score)));
    }

    #[test]
    fn removing_a_conversation_clears_every_table() {
        let mut index = SearchIndex::open_in_memory().unwrap();
        let conversation = conversation(&[("user", "hello there")]);
        let plan = index.plan(&conversation).unwrap();
        index
            .apply(
                &conversation.id,
                conversation.updated_at,
                &plan,
                &[vector(1.0)],
            )
            .unwrap();
        assert_eq!(index.chunk_count().unwrap(), 1);

        index.remove_conversation(&conversation.id).unwrap();
        assert_eq!(index.chunk_count().unwrap(), 0);
        assert!(index.indexed_at(&conversation.id).unwrap().is_none());
        assert!(index.search_keywords("hello", 5).unwrap().is_empty());
    }

    #[test]
    fn reader_connection_sees_written_data() {
        let path = temp_path("reader");
        {
            let mut index = SearchIndex::open(&path).unwrap();
            let conversation = conversation(&[("user", "shared data")]);
            let plan = index.plan(&conversation).unwrap();
            index
                .apply(
                    &conversation.id,
                    conversation.updated_at,
                    &plan,
                    &[vector(1.0)],
                )
                .unwrap();
        }
        let reader = SearchIndex::open_reader(&path).unwrap();
        assert_eq!(reader.chunk_count().unwrap(), 1);
        assert!(!reader.search_keywords("shared", 5).unwrap().is_empty());
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn reopening_the_same_file_keeps_the_index() {
        let path = temp_path("reopen");
        {
            let mut index = SearchIndex::open(&path).unwrap();
            let conversation = conversation(&[("user", "persist me")]);
            let plan = index.plan(&conversation).unwrap();
            index
                .apply(
                    &conversation.id,
                    conversation.updated_at,
                    &plan,
                    &[vector(1.0)],
                )
                .unwrap();
        }
        let index = SearchIndex::open(&path).unwrap();
        assert_eq!(index.chunk_count().unwrap(), 1);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }
