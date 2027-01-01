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

mod analysis;
#[cfg(test)]
mod tests;
pub(crate) use analysis::*;
