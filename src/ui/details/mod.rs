//! Right-hand chat details panel, context meter and their formatting helpers.

use crate::app::AppState;
use crate::formatting::{format_compact, format_grouped};
use crate::metrics::{
    PerformanceAverages, ResponseMetrics, estimate_tokens, performance_averages, format_seconds, format_speed,
};
use crate::renderer;
use crate::store;
use crate::ui::context::UiContext;
use crate::ui::models::selected_model;
use gtk4::prelude::*;
use std::sync::{Arc, Mutex};

mod context_log;
mod controls;
mod graph;
mod refresh;
mod tokens_perf;
mod widgets;

#[cfg(test)]
mod tests;

pub(crate) use controls::*;
pub(crate) use graph::*;
pub(crate) use refresh::*;
pub(crate) use widgets::*;
