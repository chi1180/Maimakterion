    use super::*;

    #[test]
    fn maps_ollama_usage_to_input_output_and_total() {
        let metrics = ResponseMetrics {
            prompt_eval_count: Some(120),
            eval_count: Some(80),
            ..Default::default()
        };

        assert_eq!(metrics.input_tokens(), Some(120));
        assert_eq!(metrics.output_tokens(), Some(80));
        assert_eq!(metrics.total_tokens(), Some(200));
    }

    #[test]
    fn total_tokens_needs_both_counts() {
        let input_only = ResponseMetrics {
            prompt_eval_count: Some(120),
            ..Default::default()
        };
        assert_eq!(input_only.total_tokens(), None);

        let output_only = ResponseMetrics {
            eval_count: Some(80),
            ..Default::default()
        };
        assert_eq!(output_only.total_tokens(), None);
    }

    #[test]
    fn rates_use_nanosecond_durations() {
        let metrics = ResponseMetrics {
            prompt_eval_count: Some(128),
            prompt_eval_duration: Some(256_000_000), // 0.256 s
            eval_count: Some(256),
            eval_duration: Some(2_000_000_000), // 2 s
            ..Default::default()
        };

        assert_eq!(metrics.prompt_tokens_per_second(), Some(500.0));
        assert_eq!(metrics.output_tokens_per_second(), Some(128.0));
        assert_eq!(metrics_prompt_speed(&metrics), Some(500.0));
        assert_eq!(metrics_speed(&metrics), Some(128.0));
    }

    #[test]
    fn rates_ignore_missing_or_zero_durations() {
        let no_duration = ResponseMetrics {
            prompt_eval_count: Some(10),
            eval_count: Some(20),
            ..Default::default()
        };
        assert_eq!(no_duration.prompt_tokens_per_second(), None);
        assert_eq!(no_duration.output_tokens_per_second(), None);

        let zero_duration = ResponseMetrics {
            prompt_eval_count: Some(10),
            prompt_eval_duration: Some(0),
            eval_count: Some(20),
            eval_duration: Some(0),
            ..Default::default()
        };
        assert_eq!(zero_duration.prompt_tokens_per_second(), None);
        assert_eq!(zero_duration.output_tokens_per_second(), None);
    }

    #[test]
    fn speed_falls_back_to_client_measured_span() {
        let metrics = ResponseMetrics {
            eval_count: Some(40),
            first_content_token_secs: Some(1.0),
            total_elapsed_secs: Some(3.0),
            ..Default::default()
        };

        assert_eq!(metrics_speed(&metrics), Some(20.0));
        assert_eq!(metrics_generation_seconds(&metrics), Some(2.0));
    }

    #[test]
    fn estimates_tokens_for_ascii_and_dense_scripts() {
        assert_eq!(estimate_tokens("hello"), 2);
        assert_eq!(estimate_tokens("あ"), 1);
        assert_eq!(estimate_tokens(""), 0);
    }

    fn answer(gen_secs: u64, load_ns: u64, total_ns: u64) -> ResponseMetrics {
        ResponseMetrics {
            eval_duration: Some(gen_secs * 1_000_000_000),
            load_duration: Some(load_ns),
            total_duration: Some(total_ns),
            ..Default::default()
        }
    }

    #[test]
    fn model_load_only_counts_real_loads() {
        // Already-resident model: Ollama reports ~1 ms.
        let cached = answer(2, 1_400_000, 3_000_000_000);
        assert_eq!(metrics_model_load_seconds(&cached), None);

        // Exactly at the threshold is still treated as not-a-load.
        let borderline = answer(2, 100_000_000, 3_000_000_000);
        assert_eq!(metrics_model_load_seconds(&borderline), None);

        // Real reload: tens of seconds.
        let loaded = answer(2, 38_000_000_000, 40_000_000_000);
        assert_eq!(metrics_model_load_seconds(&loaded), Some(38.0));

        let unreported = ResponseMetrics::default();
        assert_eq!(metrics_model_load_seconds(&unreported), None);
    }

    #[test]
    fn performance_averages_span_all_answers_and_skip_cached_loads() {
        // Turn 1 loaded the model (38 s); turns 2 and 3 were served from
        // the resident model (~1 ms load reported). The load average must
        // be over turn 1 alone, not dragged down by the cached turns.
        let averages = performance_averages(&[
            answer(2, 38_000_000_000, 40_000_000_000),
            answer(4, 1_400_000, 5_000_000_000),
            answer(6, 900_000, 7_000_000_000),
        ]);

        assert_eq!(averages.measured_answers, 3);
        assert_eq!(averages.model_load_count, 1);
        assert_eq!(averages.model_load_secs, Some(38.0));
        assert_eq!(averages.generation_secs, Some(4.0));
        assert_eq!(averages.total_secs, Some((40.0 + 5.0 + 7.0) / 3.0));
        assert!(averages.has_any());
    }

    #[test]
    fn performance_averages_without_loads_have_no_model_load() {
        let averages = performance_averages(&[answer(2, 1_000_000, 3_000_000_000)]);

        assert_eq!(averages.model_load_count, 0);
        assert_eq!(averages.model_load_secs, None);
        assert_eq!(averages.generation_secs, Some(2.0));
        assert!(averages.has_any());
    }

    #[test]
    fn performance_averages_of_nothing_are_empty() {
        let averages = performance_averages(&[]);
        assert_eq!(averages, PerformanceAverages::default());
        assert!(!averages.has_any());

        let unmeasured = performance_averages(&[ResponseMetrics::default()]);
        assert_eq!(unmeasured.measured_answers, 1);
        assert!(!unmeasured.has_any());
    }
