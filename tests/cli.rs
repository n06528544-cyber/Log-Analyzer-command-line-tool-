//! End-to-end tests: run the real compiled binary, exactly like a user
//! would, and check its exit code and stdout.
//!
//! `env!("CARGO_BIN_EXE_log-analyzer")` is provided by Cargo during
//! integration tests and points at the binary it just built.

use std::path::PathBuf;
use std::process::Command;

fn write_temp_log(test_name: &str, contents: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!(
        "log-analyzer-cli-test-{test_name}-{}.log",
        std::process::id()
    ));
    std::fs::write(&path, contents).expect("test must be able to write its temp log");
    path
}

fn run_binary(args: &[&str]) -> std::process::Output {
    // The binary path is an absolute path string, so `.arg(...)` values
    // like "--level" cannot be confused with the program name.
    let binary = env!("CARGO_BIN_EXE_log-analyzer");
    Command::new(binary)
        .args(args)
        .output()
        .expect("the compiled binary must be runnable")
}

const SAMPLE: &str = "\
2026-12-26 10:05:40 INFO Server started
2026-12-26 10:12:44 ERROR Database timeout
2026-12-26 10:15:03 ERROR Database timeout
a malformed line
";

#[test]
fn text_mode_prints_the_report() {
    let path = write_temp_log("text", SAMPLE);
    let output = run_binary(&[path.to_str().expect("temp path is UTF-8")]);

    assert!(output.status.success(), "binary must exit 0 on valid input");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("Total entries: 3"), "stdout was:\n{stdout}");
    assert!(stdout.contains("Errors: 2"), "stdout was:\n{stdout}");
    assert!(stdout.contains("Skipped lines: 1"), "stdout was:\n{stdout}");
    assert!(
        stdout.contains("  2 x Database timeout"),
        "stdout was:\n{stdout}"
    );

    let _ = std::fs::remove_file(&path);
}

#[test]
fn json_mode_and_level_filter_work_together() {
    let path = write_temp_log("json", SAMPLE);
    let output = run_binary(&[
        path.to_str().expect("temp path is UTF-8"),
        "--level",
        "ERROR",
        "--json",
    ]);

    assert!(output.status.success(), "binary must exit 0 on valid input");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let value: serde_json::Value =
        serde_json::from_str(&stdout).expect("stdout must be one JSON document");
    // SAMPLE has 2 ERROR entries (and 1 INFO, filtered out).
    assert_eq!(value["total_entries"], 2);
    assert_eq!(value["errors"], 2);
    assert_eq!(value["skipped_lines"], 1);
    assert_eq!(value["level_filter"], "ERROR");

    let _ = std::fs::remove_file(&path);
}

#[test]
fn date_range_filter_is_inclusive_and_composes_with_level() {
    let path = write_temp_log("range", SAMPLE);
    // SAMPLE entries: 10:05:40 INFO, 10:12:44 ERROR, 10:15:03 ERROR.
    // The window below starts and ends exactly on the two ERROR
    // entries; the INFO entry is before it.
    let output = run_binary(&[
        path.to_str().expect("temp path is UTF-8"),
        "--since",
        "2026-12-26 10:12:44",
        "--until",
        "2026-12-26 10:15:03",
        "--json",
    ]);

    assert!(output.status.success(), "binary must exit 0 on valid input");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let value: serde_json::Value =
        serde_json::from_str(&stdout).expect("stdout must be one JSON document");
    assert_eq!(value["total_entries"], 2);
    assert_eq!(value["errors"], 2);
    assert_eq!(value["skipped_lines"], 1);
    assert_eq!(value["since"], "2026-12-26 10:12:44");
    assert_eq!(value["until"], "2026-12-26 10:15:03");
    assert!(value["level_filter"].is_null());

    let _ = std::fs::remove_file(&path);
}

#[test]
fn inverted_date_range_fails_with_a_helpful_message() {
    let path = write_temp_log("inverted", SAMPLE);
    let output = run_binary(&[
        path.to_str().expect("temp path is UTF-8"),
        "--since",
        "2026-12-26 11:00:00",
        "--until",
        "2026-12-26 10:00:00",
    ]);

    assert!(!output.status.success(), "an inverted range must fail");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("is after --until"),
        "stderr should explain the problem, was:\n{stderr}"
    );

    let _ = std::fs::remove_file(&path);
}

#[test]
fn malformed_since_fails_with_a_helpful_message() {
    let path = write_temp_log("bad-since", SAMPLE);
    let output = run_binary(&[
        path.to_str().expect("temp path is UTF-8"),
        "--since",
        "2026-12-26",
    ]);

    assert!(!output.status.success(), "a malformed --since must fail");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("invalid --since timestamp"),
        "stderr should explain the problem, was:\n{stderr}"
    );

    let _ = std::fs::remove_file(&path);
}

#[test]
fn missing_file_exits_non_zero_with_a_helpful_message() {
    let missing = std::env::temp_dir().join("log-analyzer-cli-test-missing.log");
    let output = run_binary(&[missing.to_str().expect("temp path is UTF-8")]);

    assert!(!output.status.success(), "a missing file must fail");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("could not open log file"),
        "stderr should explain the problem, was:\n{stderr}"
    );
}

#[test]
fn no_arguments_shows_usage_and_fails() {
    let output = run_binary(&[]);

    assert!(!output.status.success(), "file arguments are required");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("Usage:"),
        "clap should print usage help, was:\n{stderr}"
    );
}
