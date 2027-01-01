
use super::*;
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

