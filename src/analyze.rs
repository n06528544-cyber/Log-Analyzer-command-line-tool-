//! Streaming analysis: read log files line by line and fold every valid
//! entry into a [`LogStats`] summary.
//!
//! Memory stays small no matter how big the input is: we only keep
//! counters plus one count per *distinct message* and per *distinct hour*,
//! never the lines themselves.

use std::collections::{BTreeMap, HashMap};
use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::Path;

use anyhow::{Context, Result};
use regex::Regex;
use serde::Serialize;

use crate::log::{parse_line, LogEntry, LogLevel, LOG_LINE_PATTERN};

/// How often one message text occurred.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MessageCount {
    pub message: String,
    pub count: usize,
}

/// How many entries fell into one hour bucket, e.g. `"2026-12-26 10"`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct HourCount {
    pub hour: String,
    pub count: usize,
}

/// Running totals built up while streaming the input files.
#[derive(Debug, Default)]
pub struct LogStats {
    pub total_entries: usize,
    pub errors: usize,
    pub skipped_lines: usize,
    message_counts: HashMap<String, usize>,
    // BTreeMap (not HashMap) because it iterates in sorted key order,
    // which for "YYYY-MM-DD HH" keys is chronological order for free.
    entries_per_hour: BTreeMap<String, usize>,
}

impl LogStats {
    /// Fold one parsed entry into the totals. Takes ownership of the
    /// entry so its `message` String can be *moved* into the map
    /// instead of cloned.
    pub fn record(&mut self, entry: LogEntry) {
        self.total_entries += 1;
        if entry.level == LogLevel::Error {
            self.errors += 1;
        }

        // Copy the hour BEFORE we move `entry.message` out of the struct.
        // After a partial move like that, borrowing the whole entry
        // (entry.hour()) would no longer be allowed.
        let hour = entry.hour().to_owned();

        // The entry API looks the key up once: `or_insert` stores 0 only
        // for a brand-new message, then we count this occurrence.
        // `entry.message` is moved into the map on first sight.
        *self.message_counts.entry(entry.message).or_insert(0) += 1;
        *self.entries_per_hour.entry(hour).or_insert(0) += 1;
    }

    /// The `n` most frequent messages, most frequent first.
    ///
    /// Ties are broken alphabetically by message text. HashMap iteration
    /// order is deliberately random, so without this tie-break the output
    /// (and the tests!) would change from run to run.
    pub fn top_messages(&self, n: usize) -> Vec<MessageCount> {
        let mut messages: Vec<MessageCount> = self
            .message_counts
            .iter()
            .map(|(message, count)| MessageCount {
                message: message.clone(),
                count: *count,
            })
            .collect();

        messages.sort_by(|a, b| {
            b.count
                .cmp(&a.count)
                .then_with(|| a.message.cmp(&b.message))
        });
        messages.truncate(n);
        messages
    }

    /// Entries per hour, in chronological order (BTreeMap guarantees it).
    pub fn entries_per_hour(&self) -> Vec<HourCount> {
        self.entries_per_hour
            .iter()
            .map(|(hour, count)| HourCount {
                hour: hour.clone(),
                count: *count,
            })
            .collect()
    }
}

/// Analyze `paths` (one or many files) and combine everything into a
/// single [`LogStats`].
///
/// Useful for interviews — every signature tells an ownership story:
/// * `paths: &[P]` borrows the caller's list; we don't own the CLI args.
///   `P: AsRef<Path>` lets callers pass `PathBuf`, `&Path` or `&str` lists.
/// * `level_filter: Option<LogLevel>` is `Copy`, so passing it costs nothing.
/// * Files are processed one at a time, streaming, so only one file
///   handle is open at any moment.
///
/// Filtering semantics: when a level filter is set, only entries of that
/// level are counted at all (total, errors, top messages, per-hour).
/// Malformed lines have no level, so they are always counted as skipped.
pub fn analyze_files<P: AsRef<Path>>(
    paths: &[P],
    level_filter: Option<LogLevel>,
) -> Result<LogStats> {
    // Compile the pattern ONCE and reuse it for every line of every file.
    // Regexes are comparatively expensive to build, and `&Regex` can be
    // shared freely because using it needs no mutable access.
    let regex = Regex::new(LOG_LINE_PATTERN)
        .context("failed to compile the log-line pattern (this is a bug in our program)")?;

    let mut stats = LogStats::default();

    for path in paths {
        let path = path.as_ref();
        let file = File::open(path)
            .with_context(|| format!("could not open log file '{}'", path.display()))?;
        let reader = BufReader::new(file);

        // `lines()` streams: each iteration yields one owned String and
        // discards it before the next read. A 10 GB file uses the same
        // memory as a 10 KB one.
        for line in reader.lines() {
            let line =
                line.with_context(|| format!("could not read log file '{}'", path.display()))?;

            match parse_line(&line, &regex) {
                Some(entry) => {
                    if level_filter.is_none_or(|want| entry.level == want) {
                        stats.record(entry);
                    }
                }
                None => stats.skipped_lines += 1,
            }
        }
    }

    Ok(stats)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    /// Write `contents` to a uniquely named temp file and return its path.
    /// Tests run in parallel by default, hence one file name per test.
    fn write_temp_log(test_name: &str, contents: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!(
            "log-analyzer-test-{test_name}-{}.log",
            std::process::id()
        ));
        std::fs::write(&path, contents).expect("test must be able to write its temp log");
        path
    }

    fn remove_temp_log(path: &Path) {
        let _ = std::fs::remove_file(path);
    }

    const SAMPLE: &str = "\
2026-12-26 10:05:40 INFO Server started
2026-12-26 10:06:02 INFO User alice logged in
2026-12-26 10:07:15 WARN Disk space low
2026-12-26 10:12:44 ERROR Database timeout
2026-12-26 10:15:03 ERROR Database timeout
this line is not a log line
2026-12-26 11:05:55 ERROR Database timeout
2026-12-26 11:09:20 INFO Server started
";

    #[test]
    fn counts_totals_errors_and_skipped_lines() {
        let path = write_temp_log("counts", SAMPLE);
        let files = [path];
        let stats = analyze_files(&files, None).expect("valid temp file");

        assert_eq!(stats.total_entries, 7);
        assert_eq!(stats.errors, 3);
        assert_eq!(stats.skipped_lines, 1);

        remove_temp_log(&files[0]);
    }

    #[test]
    fn level_filter_counts_only_matching_entries() {
        let path = write_temp_log("filter", SAMPLE);
        let files = [path];

        let errors_only = analyze_files(&files, Some(LogLevel::Error)).expect("valid temp file");
        assert_eq!(errors_only.total_entries, 3);
        assert_eq!(errors_only.errors, 3);
        // Skipped lines have no level, so they are always counted.
        assert_eq!(errors_only.skipped_lines, 1);
        assert_eq!(
            errors_only.top_messages(3),
            vec![MessageCount {
                message: "Database timeout".to_string(),
                count: 3,
            }]
        );

        let info_only = analyze_files(&files, Some(LogLevel::Info)).expect("valid temp file");
        assert_eq!(info_only.total_entries, 3);
        assert_eq!(info_only.errors, 0);

        remove_temp_log(&files[0]);
    }

    #[test]
    fn top_messages_are_sorted_with_alphabetical_tie_break() {
        let path = write_temp_log("top", SAMPLE);
        let files = [path];
        let stats = analyze_files(&files, None).expect("valid temp file");

        // "Database timeout" appears 3 times, "Server started" 2 times,
        // and "Disk space low" / "User alice logged in" once each.
        // top(3) therefore cuts off one of the x1 messages; the
        // alphabetical tie-break makes the surviving order deterministic:
        // "Disk space low" < "User alice logged in".
        assert_eq!(
            stats.top_messages(3),
            vec![
                MessageCount {
                    message: "Database timeout".to_string(),
                    count: 3,
                },
                MessageCount {
                    message: "Server started".to_string(),
                    count: 2,
                },
                MessageCount {
                    message: "Disk space low".to_string(),
                    count: 1,
                },
            ]
        );
        // top = 0 shows nothing; top beyond the distinct count shows all.
        assert!(stats.top_messages(0).is_empty());
        assert_eq!(stats.top_messages(100).len(), 4);

        remove_temp_log(&files[0]);
    }

    #[test]
    fn entries_per_hour_come_out_in_time_order() {
        // Hours deliberately out of order in the file (11 before 10).
        let contents = "\
2026-12-26 11:05:00 INFO Later hour first in file
2026-12-26 10:05:00 INFO Earlier hour second in file
2026-12-26 11:06:00 INFO Same later hour again
";
        let path = write_temp_log("hours", contents);
        let files = [path];
        let stats = analyze_files(&files, None).expect("valid temp file");

        assert_eq!(
            stats.entries_per_hour(),
            vec![
                HourCount {
                    hour: "2026-12-26 10".to_string(),
                    count: 1,
                },
                HourCount {
                    hour: "2026-12-26 11".to_string(),
                    count: 2,
                },
            ]
        );

        remove_temp_log(&files[0]);
    }

    #[test]
    fn empty_file_yields_zeroes() {
        let path = write_temp_log("empty", "");
        let files = [path];
        let stats = analyze_files(&files, None).expect("empty file is valid input");

        assert_eq!(stats.total_entries, 0);
        assert_eq!(stats.errors, 0);
        assert_eq!(stats.skipped_lines, 0);
        assert!(stats.top_messages(3).is_empty());
        assert!(stats.entries_per_hour().is_empty());

        remove_temp_log(&files[0]);
    }

    #[test]
    fn several_files_are_combined_into_one_report() {
        let first = write_temp_log("multi-a", "2026-12-26 10:05:40 ERROR Database timeout\n");
        let second = write_temp_log(
            "multi-b",
            "\
2026-12-26 10:06:40 ERROR Database timeout
garbage line
2026-12-26 11:06:40 INFO Server started
",
        );

        let files = [first, second];
        let stats = analyze_files(&files, None).expect("valid temp files");

        assert_eq!(stats.total_entries, 3);
        assert_eq!(stats.errors, 2);
        assert_eq!(stats.skipped_lines, 1);
        assert_eq!(
            stats.top_messages(1),
            vec![MessageCount {
                message: "Database timeout".to_string(),
                count: 2,
            }]
        );

        remove_temp_log(&files[0]);
        remove_temp_log(&files[1]);
    }

    #[test]
    fn missing_file_is_an_error_not_a_panic() {
        let missing = std::env::temp_dir().join("log-analyzer-test-does-not-exist.log");
        let result = analyze_files(&[missing], None);

        assert!(result.is_err());
        let message = format!("{result:?}");
        assert!(
            message.contains("could not open log file"),
            "error should explain what went wrong, got: {message}"
        );
    }
}
