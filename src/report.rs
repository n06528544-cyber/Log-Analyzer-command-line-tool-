//! Turning a [`LogStats`] summary into text. Nothing in here knows about
//! files, the CLI or regexes — it only renders data it is given.
//!
//! Both renderers *return* a `String` instead of printing directly.
//! That keeps them testable (no capturing stdout) and lets `main`
//! decide where the output goes.

use std::path::Path;

use anyhow::Result;
use serde::Serialize;

use crate::analyze::{Filters, HourCount, LogStats, MessageCount};
use crate::log::LogLevel;

/// The JSON shape of the report. Field order here is the field order
/// in the JSON output, because serde serialises structs in order.
#[derive(Debug, Serialize)]
struct Report {
    total_entries: usize,
    errors: usize,
    skipped_lines: usize,
    level_filter: Option<LogLevel>,
    since: Option<String>,
    until: Option<String>,
    top_messages: Vec<MessageCount>,
    entries_per_hour: Vec<HourCount>,
}

/// Build the report data shared by the text and JSON renderers.
/// The filter strings are copied into owned `String`s here: the report
/// must be self-contained data, independent of the caller's arguments.
fn build_report(stats: &LogStats, filters: Filters<'_>, top: usize) -> Report {
    Report {
        total_entries: stats.total_entries,
        errors: stats.errors,
        skipped_lines: stats.skipped_lines,
        level_filter: filters.level,
        since: filters.since.map(str::to_owned),
        until: filters.until.map(str::to_owned),
        top_messages: stats.top_messages(top),
        entries_per_hour: stats.entries_per_hour(),
    }
}

/// Render the human-readable plain-text report.
pub fn render_text<P: AsRef<Path>>(
    stats: &LogStats,
    files: &[P],
    filters: Filters<'_>,
    top: usize,
) -> String {
    let report = build_report(stats, filters, top);

    let file_names: Vec<String> = files
        .iter()
        .map(|p| p.as_ref().display().to_string())
        .collect();

    let mut out = String::new();
    out.push_str("Log analysis report\n");
    out.push_str("===================\n");
    out.push_str(&format!("Files: {}\n", file_names.join(", ")));
    if let Some(level) = report.level_filter {
        out.push_str(&format!("Level filter: {level}\n"));
    }
    if let Some(since) = &report.since {
        out.push_str(&format!("Since: {since}\n"));
    }
    if let Some(until) = &report.until {
        out.push_str(&format!("Until: {until}\n"));
    }
    out.push_str(&format!("Total entries: {}\n", report.total_entries));
    out.push_str(&format!("Errors: {}\n", report.errors));
    out.push_str(&format!("Skipped lines: {}\n", report.skipped_lines));

    out.push_str(&format!("\nTop {top} messages:\n"));
    if report.top_messages.is_empty() {
        out.push_str("  (none)\n");
    } else {
        for item in &report.top_messages {
            out.push_str(&format!("  {} x {}\n", item.count, item.message));
        }
    }

    out.push_str("\nEntries per hour:\n");
    if report.entries_per_hour.is_empty() {
        out.push_str("  (none)\n");
    } else {
        for item in &report.entries_per_hour {
            out.push_str(&format!("  {}: {}\n", item.hour, item.count));
        }
    }

    // `main` adds the final newline with `println!`.
    out.trim_end().to_owned()
}

/// Render the report as pretty-printed JSON (2-space indent).
pub fn render_json(stats: &LogStats, filters: Filters<'_>, top: usize) -> Result<String> {
    let report = build_report(stats, filters, top);
    // Serialising this plain data cannot fail in practice, but we still
    // return it as a Result instead of unwrap()ing: errors belong to the
    // caller, who knows how to show them.
    let json = serde_json::to_string_pretty(&report)?;
    Ok(json)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::log::LogEntry;
    use std::path::PathBuf;

    fn sample_stats() -> LogStats {
        let mut stats = LogStats::default();
        stats.record(LogEntry {
            timestamp: "2026-12-26 10:05:40".to_string(),
            level: LogLevel::Error,
            message: "Database timeout".to_string(),
        });
        stats.record(LogEntry {
            timestamp: "2026-12-26 10:06:40".to_string(),
            level: LogLevel::Info,
            message: "Server started".to_string(),
        });
        stats.record(LogEntry {
            timestamp: "2026-12-26 11:06:40".to_string(),
            level: LogLevel::Error,
            message: "Database timeout".to_string(),
        });
        stats
    }

    #[test]
    fn text_report_shows_totals_top_messages_and_hours() {
        let stats = sample_stats();
        let files = [Path::new("sample.log")];
        let text = render_text(&stats, &files, Filters::default(), 3);

        assert!(text.contains("Files: sample.log"), "got:\n{text}");
        assert!(text.contains("Total entries: 3"), "got:\n{text}");
        assert!(text.contains("Errors: 2"), "got:\n{text}");
        assert!(text.contains("Skipped lines: 0"), "got:\n{text}");
        assert!(text.contains("  2 x Database timeout"), "got:\n{text}");
        assert!(text.contains("  2026-12-26 10: 2"), "got:\n{text}");
        assert!(text.contains("  2026-12-26 11: 1"), "got:\n{text}");
        // No filter was requested, so no filter line is shown.
        assert!(!text.contains("Level filter:"), "got:\n{text}");
        assert!(!text.contains("Since:"), "got:\n{text}");
        assert!(!text.contains("Until:"), "got:\n{text}");
    }

    #[test]
    fn text_report_shows_active_filters_when_set() {
        let stats = sample_stats();
        // An empty slice needs a type annotation: with a generic
        // `files: &[P]` parameter, `&[]` alone leaves P ambiguous.
        let no_files: Vec<PathBuf> = Vec::new();
        let filters = Filters {
            level: Some(LogLevel::Error),
            since: Some("2026-12-26 10:00:00"),
            until: Some("2026-12-26 11:00:00"),
        };
        let text = render_text(&stats, &no_files, filters, 3);
        assert!(text.contains("Level filter: ERROR"), "got:\n{text}");
        assert!(text.contains("Since: 2026-12-26 10:00:00"), "got:\n{text}");
        assert!(text.contains("Until: 2026-12-26 11:00:00"), "got:\n{text}");
    }

    #[test]
    fn empty_stats_render_none_placeholders() {
        let stats = LogStats::default();
        let no_files: Vec<PathBuf> = Vec::new();
        let text = render_text(&stats, &no_files, Filters::default(), 3);
        assert!(text.contains("Total entries: 0"), "got:\n{text}");
        assert!(text.contains("  (none)"), "got:\n{text}");
    }

    #[test]
    fn json_report_has_the_expected_fields() {
        let stats = sample_stats();
        let filters = Filters {
            level: Some(LogLevel::Error),
            since: Some("2026-12-26 10:00:00"),
            ..Filters::default()
        };
        let json = render_json(&stats, filters, 1).expect("serialising plain data must succeed");

        // Parse it back instead of comparing raw strings: JSON object
        // key order is not something consumers should depend on.
        let value: serde_json::Value =
            serde_json::from_str(&json).expect("output must be valid JSON");
        assert_eq!(value["total_entries"], 3);
        assert_eq!(value["errors"], 2);
        assert_eq!(value["skipped_lines"], 0);
        assert_eq!(value["level_filter"], "ERROR");
        assert_eq!(value["since"], "2026-12-26 10:00:00");
        assert!(value["until"].is_null());
        assert_eq!(value["top_messages"][0]["message"], "Database timeout");
        assert_eq!(value["top_messages"][0]["count"], 2);
        assert_eq!(value["top_messages"].as_array().unwrap().len(), 1);
        assert_eq!(value["entries_per_hour"][0]["hour"], "2026-12-26 10");
        assert_eq!(value["entries_per_hour"][0]["count"], 2);
        assert_eq!(value["entries_per_hour"][1]["count"], 1);
    }

    #[test]
    fn json_level_filter_is_null_when_not_set() {
        let stats = LogStats::default();
        let json = render_json(&stats, Filters::default(), 0).expect("serialising must succeed");
        let value: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert!(value["level_filter"].is_null());
        assert!(value["since"].is_null());
        assert!(value["until"].is_null());
        assert_eq!(value["top_messages"].as_array().unwrap().len(), 0);
    }
}
