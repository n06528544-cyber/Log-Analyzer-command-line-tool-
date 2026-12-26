//! Parsing one log line into a [`LogEntry`].
//!
//! Input format (one entry per line):
//!
//! ```text
//! 2026-12-26 10:05:40 ERROR Database timeout
//! ```
//!
//! A line that does not match this shape is *malformed*. Malformed lines are
//! not fatal errors: the caller counts them as "skipped" and moves on.
//! That is why [`parse_line`] returns `Option<LogEntry>` (`None` = skipped)
//! instead of a `Result`.

use std::fmt;
use std::str::FromStr;

use regex::Regex;
use serde::Serialize;

/// The severity level of a log entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum LogLevel {
    Info,
    Warn,
    Error,
}

impl LogLevel {
    /// Upper-case name, e.g. `"ERROR"`. The return value is a `&'static str`:
    /// it borrows nothing and never needs to be freed.
    pub fn as_str(&self) -> &'static str {
        match self {
            LogLevel::Info => "INFO",
            LogLevel::Warn => "WARN",
            LogLevel::Error => "ERROR",
        }
    }
}

impl fmt::Display for LogLevel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Parse a level from text, ignoring case: `"error"`, `"Error"` and
/// `"ERROR"` all mean [`LogLevel::Error`].
///
/// This one implementation serves two callers: the log parser below and
/// clap, which automatically uses `FromStr` for `--level` arguments.
/// One source of truth means the CLI and the file format can never
/// disagree about what a valid level is.
impl FromStr for LogLevel {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        // `to_ascii_uppercase` creates a NEW owned String; `s` is only
        // borrowed, so the caller's text is never modified.
        match s.to_ascii_uppercase().as_str() {
            "INFO" => Ok(LogLevel::Info),
            "WARN" => Ok(LogLevel::Warn),
            "ERROR" => Ok(LogLevel::Error),
            _ => Err(format!(
                "invalid log level '{s}': expected INFO, WARN or ERROR"
            )),
        }
    }
}

/// One successfully parsed log line.
///
/// All fields are owned `String`s on purpose: pattern matches borrow from
/// the input line, but that line is thrown away after each loop iteration,
/// so an entry that outlives it must own its text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogEntry {
    /// Full timestamp, e.g. `"2026-12-26 10:05:40"`.
    pub timestamp: String,
    pub level: LogLevel,
    pub message: String,
}

impl LogEntry {
    /// The hour this entry belongs to, e.g. `"2026-12-26 10"`.
    ///
    /// This borrows from `self` (no copy). Slicing at byte 13 is safe
    /// because the parser guarantees the first 13 bytes are ASCII
    /// (`YYYY-MM-DD HH`), and ASCII bytes are always char boundaries.
    pub fn hour(&self) -> &str {
        &self.timestamp[..13]
    }
}

/// The pattern every valid line must match, with capture groups:
/// 1 = date, 2 = time, 3 = level, 4 = message.
pub const LOG_LINE_PATTERN: &str =
    r"^(\d{4}-\d{2}-\d{2}) (\d{2}:\d{2}:\d{2}) (INFO|WARN|ERROR) (.+)$";

/// Does `s` have the exact timestamp shape `YYYY-MM-DD HH:MM:SS`?
///
/// Like the log parser, this checks *shape only*, not calendar sanity:
/// `"2026-99-40 25:61:00"` passes. Keeping one consistent definition of
/// "looks like a timestamp" everywhere is deliberate (see README
/// limitations).
///
/// No allocation and no regex: the string is borrowed and its bytes are
/// inspected by position — separators at fixed offsets, digits elsewhere.
pub fn is_valid_timestamp(s: &str) -> bool {
    let bytes = s.as_bytes();
    if bytes.len() != 19 {
        return false;
    }
    for (i, byte) in bytes.iter().enumerate() {
        let ok = match i {
            4 | 7 => *byte == b'-',
            10 => *byte == b' ',
            13 | 16 => *byte == b':',
            _ => byte.is_ascii_digit(),
        };
        if !ok {
            return false;
        }
    }
    true
}

/// Parse one line. Returns `None` if the line is malformed.
///
/// Borrowing notes:
/// * `line` and `re` are borrowed (`&str`, `&Regex`) — this function does
///   not take ownership of either, so the caller can reuse both.
/// * The returned [`LogEntry`] owns new `String`s copied out of the
///   captures, because the captures would dangle once `line` is gone.
pub fn parse_line(line: &str, re: &Regex) -> Option<LogEntry> {
    let captures = re.captures(line)?;

    // `?` on an Option inside a function returning Option means
    // "if this is None, return None from the whole function".
    // It replaces a pile of `unwrap()` calls, so nothing here can panic.
    let level_text = captures.get(3)?.as_str();
    let level = LogLevel::from_str(level_text).ok()?;

    Some(LogEntry {
        timestamp: format!(
            "{} {}",
            captures.get(1)?.as_str(),
            captures.get(2)?.as_str()
        ),
        level,
        message: captures.get(4)?.as_str().to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    // `expect` is allowed in tests (the "no unwrap/expect" rule is for
    // production code paths a user can reach).
    fn test_regex() -> Regex {
        Regex::new(LOG_LINE_PATTERN).expect("the built-in pattern must compile")
    }

    #[test]
    fn parses_a_valid_error_line() {
        let re = test_regex();
        let entry = parse_line("2026-12-26 10:05:40 ERROR Database timeout", &re)
            .expect("a well-formed line must parse");

        assert_eq!(entry.timestamp, "2026-12-26 10:05:40");
        assert_eq!(entry.level, LogLevel::Error);
        assert_eq!(entry.message, "Database timeout");
        assert_eq!(entry.hour(), "2026-12-26 10");
    }

    #[test]
    fn parses_info_and_warn_lines() {
        let re = test_regex();

        let info = parse_line("2026-12-26 09:00:00 INFO Server started", &re)
            .expect("INFO line must parse");
        assert_eq!(info.level, LogLevel::Info);

        let warn = parse_line("2026-12-26 09:01:00 WARN Disk space low", &re)
            .expect("WARN line must parse");
        assert_eq!(warn.level, LogLevel::Warn);
    }

    #[test]
    fn rejects_lines_that_do_not_match_the_format() {
        let re = test_regex();

        // Plain text with no timestamp at all.
        assert_eq!(parse_line("this is not a log line", &re), None);
        // Empty line.
        assert_eq!(parse_line("", &re), None);
        // Wrong date separators.
        assert_eq!(parse_line("2026/12/26 10:05:40 INFO Started", &re), None);
        // Unknown level: DEBUG is not one of INFO / WARN / ERROR.
        assert_eq!(parse_line("2026-12-26 10:05:40 DEBUG Details", &re), None);
        // Missing message text after the level.
        assert_eq!(parse_line("2026-12-26 10:05:40 INFO", &re), None);
        // Lower-case level: the *file format* itself is upper-case.
        assert_eq!(parse_line("2026-12-26 10:05:40 info Started", &re), None);
    }

    #[test]
    fn level_from_str_is_case_insensitive() {
        assert_eq!(LogLevel::from_str("INFO").unwrap(), LogLevel::Info);
        assert_eq!(LogLevel::from_str("warn").unwrap(), LogLevel::Warn);
        assert_eq!(LogLevel::from_str("Error").unwrap(), LogLevel::Error);
        assert!(LogLevel::from_str("DEBUG").is_err());
        assert!(LogLevel::from_str("").is_err());
    }

    #[test]
    fn timestamp_shape_check_accepts_well_shaped_timestamps() {
        assert!(is_valid_timestamp("2026-12-26 10:05:40"));
        assert!(is_valid_timestamp("1999-01-01 00:00:00"));
        // Shape only, not calendar sanity: month 99 does not exist,
        // but the *format* matches. Documented limitation, on purpose.
        assert!(is_valid_timestamp("2026-99-40 25:61:00"));
    }

    #[test]
    fn timestamp_shape_check_rejects_malformed_timestamps() {
        assert!(!is_valid_timestamp(""));
        assert!(!is_valid_timestamp("2026-12-26")); // date only, no time
        assert!(!is_valid_timestamp("2026-12-26T10:05:40")); // 'T' separator
        assert!(!is_valid_timestamp("2026-1-26 10:05:40")); // not zero-padded
        assert!(!is_valid_timestamp("2026/12/26 10:05:40")); // wrong separators
        assert!(!is_valid_timestamp("2026-12-26 10:05")); // missing seconds
        assert!(!is_valid_timestamp("abcd-12-26 10:05:40")); // letters, not digits
        assert!(!is_valid_timestamp("2026-12-26 10:05:4x")); // trailing junk digit
    }

    #[test]
    fn level_display_is_upper_case() {
        assert_eq!(LogLevel::Info.to_string(), "INFO");
        assert_eq!(LogLevel::Warn.to_string(), "WARN");
        assert_eq!(LogLevel::Error.to_string(), "ERROR");
    }
}
