use super::*;


#[test]
    fn parses_final_stream_chunk_stats() {
        let line = r#"{"model":"qwen","created_at":"2026-01-01T00:00:00Z","message":{"role":"assistant","content":""},"done":true,"done_reason":"stop","total_duration":3000000000,"load_duration":1000000000,"prompt_eval_count":42,"prompt_eval_duration":500000000,"eval_count":84,"eval_duration":1500000000}"#;
        let chunk: ChatStreamChunk = serde_json::from_str(line).unwrap();

        assert_eq!(chunk.done, Some(true));
        assert_eq!(chunk.prompt_eval_count, Some(42));
        assert_eq!(chunk.eval_count, Some(84));
        assert_eq!(chunk.total_duration, Some(3_000_000_000));
        assert_eq!(chunk.load_duration, Some(1_000_000_000));
        assert_eq!(chunk.prompt_eval_duration, Some(500_000_000));
        assert_eq!(chunk.eval_duration, Some(1_500_000_000));

        let metrics = ResponseMetrics {
            prompt_eval_count: chunk.prompt_eval_count,
            eval_count: chunk.eval_count,
            total_duration: chunk.total_duration,
            load_duration: chunk.load_duration,
            prompt_eval_duration: chunk.prompt_eval_duration,
            eval_duration: chunk.eval_duration,
            ..Default::default()
        };
        assert_eq!(chunk.total_tokens(), Some(126));
        assert_eq!(metrics.total_tokens(), Some(126));
        assert_eq!(metrics.prompt_tokens_per_second(), Some(84.0));
        assert_eq!(metrics.output_tokens_per_second(), Some(56.0));
    }

    #[test]
    fn parses_error_stream_chunk() {
        let line = r#"{"error":"model requires more system memory"}"#;
        let chunk: ChatStreamChunk = serde_json::from_str(line).unwrap();
        assert_eq!(
            chunk.error.as_deref(),
            Some("model requires more system memory")
        );
    }
