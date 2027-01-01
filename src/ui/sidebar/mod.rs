//! Conversation sidebar rendering and selection helpers.

use crate::store;
use gtk4::prelude::*;
use libadwaita as adw;
use libadwaita::prelude::*;
use std::sync::{Arc, Mutex};

/// Whether the sidebar's pinned section is expanded. It starts collapsed and
/// the choice survives refreshes for as long as the app runs.
pub(crate) static PINNED_EXPANDED: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

pub(crate) struct SidebarEntry {
    pub(crate) id: String,
    pub(crate) title: String,
    pub(crate) pinned: bool,
    pub(crate) unread: bool,
    pub(crate) updated_at: u64,
}

/// Section a conversation falls into based on its last activity, counted in
/// local calendar days so "Today" and "Yesterday" follow the user's timezone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DateBucket {
    Today,
    Yesterday,
    Previous7Days,
    Previous30Days,
    Older,
}

impl DateBucket {
    const ALL: [DateBucket; 5] = [
        DateBucket::Today,
        DateBucket::Yesterday,
        DateBucket::Previous7Days,
        DateBucket::Previous30Days,
        DateBucket::Older,
    ];

    fn label(self) -> &'static str {
        match self {
            DateBucket::Today => "Today",
            DateBucket::Yesterday => "Yesterday",
            DateBucket::Previous7Days => "Previous 7 Days",
            DateBucket::Previous30Days => "Previous 30 Days",
            DateBucket::Older => "Older",
        }
    }
}

fn civil_day_number(year: i64, month: u32, day: u32) -> i64 {
    // Howard Hinnant's days_from_civil: days since 1970-01-01.
    let y = year - if month <= 2 { 1 } else { 0 };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let month = i64::from(month);
    let doy = (153 * (month + if month > 2 { -3 } else { 9 }) + 2) / 5 + i64::from(day) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn local_day_number(millis: u64) -> i64 {
    let seconds = (millis / 1000).min(i64::MAX as u64) as i64;
    match gtk4::glib::DateTime::from_unix_local(seconds) {
        Ok(date_time) => {
            let (year, month, day) = date_time.ymd();
            civil_day_number(i64::from(year), month as u32, day as u32)
        }
        Err(_) => (millis / 86_400_000) as i64,
    }
}

fn now_millis() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(0)
}

fn bucket_for_day(updated_day: i64, today: i64) -> DateBucket {
    match today - updated_day {
        ..=0 => DateBucket::Today,
        1 => DateBucket::Yesterday,
        2..=7 => DateBucket::Previous7Days,
        8..=30 => DateBucket::Previous30Days,
        _ => DateBucket::Older,
    }
}

fn bucket_for(updated_at: u64, today: i64) -> DateBucket {
    bucket_for_day(local_day_number(updated_at), today)
}

/// Position of `row` among the conversation rows of `list`. Unlike
/// `ListBoxRow::index`, this ignores filtering and section headers, so it lines
/// up with the conversations vector that `refresh_sidebar` renders from.

mod append;
mod refresh;
mod rows;
#[cfg(test)]
mod tests;

pub(crate) use append::*;
pub(crate) use refresh::*;
pub(crate) use rows::*;
