use crate::store;

/// Token counts and timings reported by Ollama for one completed answer,
/// plus the wall-clock times measured by the client.
#[derive(Clone, Debug, Default)]
pub(crate) struct ResponseMetrics {
    pub(crate) prompt_eval_count: Option<u64>,
    pub(crate) eval_count: Option<u64>,
    pub(crate) total_duration: Option<u64>,
    pub(crate) load_duration: Option<u64>,
    pub(crate) prompt_eval_duration: Option<u64>,
    pub(crate) eval_duration: Option<u64>,
    /// Seconds from the request being sent to the first thinking or content
    /// token, whichever arrived first.
    pub(crate) first_any_token_secs: Option<f64>,
    /// Seconds from the request being sent to the first content token.
    pub(crate) first_content_token_secs: Option<f64>,
    /// Seconds from the request being sent until the stream completed.
    pub(crate) total_elapsed_secs: Option<f64>,
}

impl ResponseMetrics {
    /// Input tokens Ollama evaluated for this request's prompt.
    pub(crate) fn input_tokens(&self) -> Option<u64> {
        self.prompt_eval_count
    }

    /// Output tokens the model generated for this request.
    pub(crate) fn output_tokens(&self) -> Option<u64> {
        self.eval_count
    }

    /// Input plus output tokens, only when Ollama reported both halves.
    pub(crate) fn total_tokens(&self) -> Option<u64> {
        match (self.prompt_eval_count, self.eval_count) {
            (Some(input), Some(output)) => Some(input + output),
            _ => None,
        }
    }

    /// Prompt-evaluation throughput. It excludes model loading and is only
    /// known when Ollama returned both the count and the duration.
    pub(crate) fn prompt_tokens_per_second(&self) -> Option<f64> {
        tokens_per_second(self.prompt_eval_count, self.prompt_eval_duration)
    }

    /// Generation throughput, `eval_count / eval_duration`. Model loading is
    /// reported separately by `load_duration` and is not part of this rate.
    pub(crate) fn output_tokens_per_second(&self) -> Option<f64> {
        tokens_per_second(self.eval_count, self.eval_duration)
    }
}

impl From<&ResponseMetrics> for store::StoredMetrics {
    fn from(metrics: &ResponseMetrics) -> Self {
        Self {
            prompt_eval_count: metrics.prompt_eval_count,
            eval_count: metrics.eval_count,
            total_duration: metrics.total_duration,
            load_duration: metrics.load_duration,
            prompt_eval_duration: metrics.prompt_eval_duration,
            eval_duration: metrics.eval_duration,
            first_any_token_secs: metrics.first_any_token_secs,
            first_content_token_secs: metrics.first_content_token_secs,
            total_elapsed_secs: metrics.total_elapsed_secs,
        }
    }
}

impl From<&store::StoredMetrics> for ResponseMetrics {
    fn from(metrics: &store::StoredMetrics) -> Self {
        Self {
            prompt_eval_count: metrics.prompt_eval_count,
            eval_count: metrics.eval_count,
            total_duration: metrics.total_duration,
            load_duration: metrics.load_duration,
            prompt_eval_duration: metrics.prompt_eval_duration,
            eval_duration: metrics.eval_duration,
            first_any_token_secs: metrics.first_any_token_secs,
            first_content_token_secs: metrics.first_content_token_secs,
            total_elapsed_secs: metrics.total_elapsed_secs,
        }
    }
}

/// Wall-clock generation time: Ollama's own eval duration when present,
/// otherwise the client-measured span between the first content token and the
/// end of the stream.
pub(crate) fn metrics_generation_seconds(metrics: &ResponseMetrics) -> Option<f64> {
    let measured = match (metrics.total_elapsed_secs, metrics.first_content_token_secs) {
        (Some(total), Some(first)) if total >= first => Some(total - first),
        (Some(total), None) => Some(total),
        _ => None,
    };
    metrics
        .eval_duration
        .map(nanos_to_secs)
        .or(measured)
        .or(metrics.total_duration.map(nanos_to_secs))
}

/// Prompt evaluation plus model load, used as a fallback for the first token
/// when no streaming timing was recorded.
pub(crate) fn metrics_prompt_seconds(metrics: &ResponseMetrics) -> Option<f64> {
    match (metrics.prompt_eval_duration, metrics.load_duration) {
        (Some(prompt), Some(load)) => Some(nanos_to_secs(prompt) + nanos_to_secs(load)),
        (Some(prompt), None) => Some(nanos_to_secs(prompt)),
        _ => None,
    }
}

pub(crate) fn metrics_first_token_seconds(metrics: &ResponseMetrics) -> Option<f64> {
    metrics
        .first_any_token_secs
        .or_else(|| metrics_prompt_seconds(metrics))
}

pub(crate) fn metrics_speed(metrics: &ResponseMetrics) -> Option<f64> {
    metrics.output_tokens_per_second().or_else(|| {
        match (metrics.eval_count, metrics_generation_seconds(metrics)) {
            (Some(count), Some(seconds)) if seconds > 0.0 => Some(count as f64 / seconds),
            _ => None,
        }
    })
}

/// Prompt-evaluation throughput: `prompt_eval_count / prompt_eval_duration`.
pub(crate) fn metrics_prompt_speed(metrics: &ResponseMetrics) -> Option<f64> {
    metrics.prompt_tokens_per_second()
}

/// Load durations at or below this were not a load. When the model is
/// already resident Ollama reports a millisecond-scale `load_duration`
/// (measured ~1 ms), while a real (re)load takes seconds (measured ~38 s
/// for the 37 GB local model); 0.1 s sits orders of magnitude from both.
const MODEL_LOAD_MIN_SECS: f64 = 0.1;

/// The load time of one answer, but only when that turn actually loaded
/// the model. Answers served by the already-loaded model are excluded so
/// they do not drag the model-load average far below the real reload cost.
pub(crate) fn metrics_model_load_seconds(metrics: &ResponseMetrics) -> Option<f64> {
    metrics
        .load_duration
        .map(nanos_to_secs)
        .filter(|secs| *secs > MODEL_LOAD_MIN_SECS)
}

/// Mean of the present values, or `None` when there are none. Negative or
/// non-finite samples are dropped rather than poisoning the average.
pub(crate) fn average_value(values: impl Iterator<Item = Option<f64>>) -> Option<f64> {
    let (sum, count) = values
        .filter_map(|value| value.filter(|value| value.is_finite() && *value >= 0.0))
        .fold((0.0, 0usize), |(sum, count), value| {
            (sum + value, count + 1)
        });
    if count == 0 {
        None
    } else {
        Some(sum / count as f64)
    }
}

/// Per-answer performance values averaged over a whole conversation, for
/// the details panel. Each field is the mean of the answers that reported
/// that measurement (speeds included: the mean of the per-answer rates).
/// Model load is stricter — only answers that actually (re)loaded the
/// model count, per `metrics_model_load_seconds`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct PerformanceAverages {
    pub(crate) generation_secs: Option<f64>,
    pub(crate) first_token_secs: Option<f64>,
    pub(crate) generation_speed: Option<f64>,
    pub(crate) prompt_speed: Option<f64>,
    pub(crate) model_load_secs: Option<f64>,
    pub(crate) total_secs: Option<f64>,
    /// Answers that carried any metrics at all.
    pub(crate) measured_answers: usize,
    /// Answers included in the model-load average.
    pub(crate) model_load_count: usize,
}

impl PerformanceAverages {
    pub(crate) fn has_any(&self) -> bool {
        [
            self.generation_secs,
            self.first_token_secs,
            self.generation_speed,
            self.prompt_speed,
            self.model_load_secs,
            self.total_secs,
        ]
        .iter()
        .any(|value| value.is_some())
    }
}

pub(crate) fn performance_averages(metrics: &[ResponseMetrics]) -> PerformanceAverages {
    PerformanceAverages {
        generation_secs: average_value(metrics.iter().map(metrics_generation_seconds)),
        first_token_secs: average_value(metrics.iter().map(metrics_first_token_seconds)),
        generation_speed: average_value(metrics.iter().map(metrics_speed)),
        prompt_speed: average_value(metrics.iter().map(metrics_prompt_speed)),
        model_load_secs: average_value(metrics.iter().map(metrics_model_load_seconds)),
        total_secs: average_value(metrics.iter().map(|m| m.total_duration.map(nanos_to_secs))),
        measured_answers: metrics.len(),
        model_load_count: metrics
            .iter()
            .filter(|metrics| metrics_model_load_seconds(metrics).is_some())
            .count(),
    }
}

pub(crate) fn format_seconds(seconds: Option<f64>) -> String {
    match seconds {
        Some(value) if value.is_finite() && value >= 0.0 => format!("{value:.2} s"),
        _ => "—".to_string(),
    }
}

pub(crate) fn format_speed(speed: Option<f64>) -> String {
    match speed {
        Some(value) if value.is_finite() && value >= 0.0 => format!("{value:.1} tokens/s"),
        _ => "—".to_string(),
    }
}

pub(crate) fn nanos_to_secs(nanos: u64) -> f64 {
    nanos as f64 / 1_000_000_000.0
}

/// Tokens per second from a count and a duration reported in nanoseconds.
/// Ollama durations are nanoseconds; a missing or zero duration yields `None`
/// instead of an infinite rate.
pub(crate) fn tokens_per_second(count: Option<u64>, duration_ns: Option<u64>) -> Option<f64> {
    match (count, duration_ns) {
        (Some(count), Some(duration)) if duration > 0 => {
            Some(count as f64 * 1_000_000_000.0 / duration as f64)
        }
        _ => None,
    }
}

pub(crate) fn estimate_tokens(text: &str) -> u64 {
    let mut quarter_tokens: u64 = 0;
    for ch in text.chars() {
        quarter_tokens += if ch.is_ascii() {
            1
        } else if is_dense_script(ch) {
            4
        } else {
            2
        };
    }
    quarter_tokens.div_ceil(4)
}

/// Scripts whose tokenizers usually emit one token per character.
fn is_dense_script(ch: char) -> bool {
    matches!(
        ch as u32,
        0x1100..=0x11FF
            | 0x1F000..=0x1FAFF
            | 0x2E80..=0x2EFF
            | 0x3000..=0x303F
            | 0x3040..=0x30FF
            | 0x3400..=0x4DBF
            | 0x4E00..=0x9FFF
            | 0xA960..=0xA97F
            | 0xAC00..=0xD7AF
            | 0xF900..=0xFAFF
            | 0xFF00..=0xFFEF
            | 0x20000..=0x2FA1F
    )
}

#[cfg(test)]
mod tests {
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
}
