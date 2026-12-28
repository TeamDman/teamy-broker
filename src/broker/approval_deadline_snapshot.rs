use crate::protocol::APPROVAL_DIALOG_EXTENSION_STEP_SECONDS;
use chrono::DateTime;
#[cfg(test)]
use chrono::FixedOffset;
use chrono::Local;
use std::time::Duration;
use std::time::Instant;

/// Immutable point-in-time view of an authoritative server-owned approval deadline.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ApprovalDeadlineSnapshot {
    pub started_instant: Instant,
    pub started_unix_ms: u64,
    pub expires_unix_ms: u64,
    pub deadline: Instant,
    pub max_deadline: Instant,
    pub initial_duration: Duration,
    pub max_duration: Duration,
    pub extension_count: u32,
    pub extension_added_secs: u64,
    pub closed: bool,
}

impl ApprovalDeadlineSnapshot {
    /// Whole microseconds remaining until `deadline` at `now` (`0` once expired).
    #[must_use]
    pub fn remaining_us_at(&self, now: Instant) -> u64 {
        u64::try_from(self.deadline.saturating_duration_since(now).as_micros()).unwrap_or(u64::MAX)
    }

    /// Whole seconds elapsed since request start at `now`.
    #[must_use]
    pub fn elapsed_secs_at(&self, now: Instant) -> u64 {
        now.saturating_duration_since(self.started_instant)
            .as_secs()
    }

    /// Total elapsed millisecond limit including all granted extensions, clamped to `max_duration`.
    #[must_use]
    pub fn current_limit_ms(&self) -> u64 {
        let initial_ms = u64::try_from(self.initial_duration.as_millis()).unwrap_or(u64::MAX);
        let max_ms = u64::try_from(self.max_duration.as_millis()).unwrap_or(u64::MAX);
        let added_ms = self.extension_added_secs.saturating_mul(1_000);
        initial_ms.saturating_add(added_ms).min(max_ms)
    }

    /// Whether this deadline is open, unexpired at `now`, and strictly below `max_deadline`.
    #[must_use]
    pub fn can_extend_at(&self, now: Instant) -> bool {
        !self.closed && now < self.deadline && self.deadline < self.max_deadline
    }

    /// Format `started_unix_ms` in local `HH:MM:SS` wall-clock time.
    #[must_use]
    pub fn format_started_clock_local(&self) -> String {
        format_started_clock_local(self.started_unix_ms)
    }

    /// Format the extension badge whenever one or more extensions have been granted.
    #[must_use]
    pub fn format_extension_label(&self) -> Option<String> {
        format_extension_label(self.extension_count, self.extension_added_secs)
    }

    /// Format the complete single-line request timeline string shown on the desktop dialog.
    #[must_use]
    pub fn format_timing_line(&self, now: Instant) -> String {
        format_timing_line(
            &self.format_started_clock_local(),
            self.elapsed_secs_at(now),
            self.extension_count,
            self.extension_added_secs,
        )
    }
}

/// Format a Unix epoch millisecond timestamp as local 24-hour `HH:MM:SS`.
#[must_use]
pub fn format_started_clock_local(started_unix_ms: u64) -> String {
    if started_unix_ms == 0 {
        return "--:--:--".to_owned();
    }
    let Ok(millis) = i64::try_from(started_unix_ms) else {
        return "--:--:--".to_owned();
    };
    DateTime::from_timestamp_millis(millis).map_or_else(
        || "--:--:--".to_owned(),
        |utc| utc.with_timezone(&Local).format("%H:%M:%S").to_string(),
    )
}

/// Format a Unix epoch millisecond timestamp as `HH:MM:SS` in an explicit fixed timezone offset.
#[cfg(test)]
#[must_use]
pub fn format_started_clock_with_offset(started_unix_ms: u64, offset_secs: i32) -> String {
    if started_unix_ms == 0 {
        return "--:--:--".to_owned();
    }
    let Some(offset) = FixedOffset::east_opt(offset_secs) else {
        return "--:--:--".to_owned();
    };
    let Ok(millis) = i64::try_from(started_unix_ms) else {
        return "--:--:--".to_owned();
    };
    DateTime::from_timestamp_millis(millis).map_or_else(
        || "--:--:--".to_owned(),
        |utc| utc.with_timezone(&offset).format("%H:%M:%S").to_string(),
    )
}

/// Format the extension indicator (`+90s added (3× +30s)`) when extensions were granted.
#[must_use]
pub fn format_extension_label(extension_count: u32, extension_added_secs: u64) -> Option<String> {
    if extension_count == 0 || extension_added_secs == 0 {
        return None;
    }
    let expected_step_total =
        u64::from(extension_count).saturating_mul(APPROVAL_DIALOG_EXTENSION_STEP_SECONDS);
    if extension_added_secs == expected_step_total {
        Some(format!(
            "+{extension_added_secs}s added ({extension_count}\u{00d7} +{APPROVAL_DIALOG_EXTENSION_STEP_SECONDS}s)"
        ))
    } else {
        Some(format!(
            "+{extension_added_secs}s added ({extension_count}\u{00d7})"
        ))
    }
}

/// Format the request timeline line (`Started HH:MM:SS · Xs ago` plus optional extension suffix).
#[must_use]
pub fn format_timing_line(
    started_clock: &str,
    elapsed_secs: u64,
    extension_count: u32,
    extension_added_secs: u64,
) -> String {
    let base = format!("Started {started_clock} \u{00b7} {elapsed_secs}s ago");
    match format_extension_label(extension_count, extension_added_secs) {
        Some(ext) => format!("{base} \u{00b7} {ext}"),
        None => base,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_started_clock_elapsed_and_extension_labels_consistently() {
        // 2026-12-28 22:27:01 UTC -> 17:27:01 at UTC-5 (-18000s)
        let utc_ms: u64 = 1_798_496_821_000;
        let clock = format_started_clock_with_offset(utc_ms, -5 * 3600);
        assert_eq!(clock, "17:27:01");
        assert_eq!(format_extension_label(0, 0), None);
        assert_eq!(
            format_extension_label(3, 90).as_deref(),
            Some("+90s added (3\u{00d7} +30s)")
        );
        assert_eq!(
            format_extension_label(2, 45).as_deref(),
            Some("+45s added (2\u{00d7})")
        );
        assert_eq!(
            format_timing_line(&clock, 42, 0, 0),
            "Started 17:27:01 \u{00b7} 42s ago"
        );
        assert_eq!(
            format_timing_line(&clock, 42, 3, 90),
            "Started 17:27:01 \u{00b7} 42s ago \u{00b7} +90s added (3\u{00d7} +30s)"
        );
    }
}
